//! The walk of a round through zones that overlap (`docs/design/ballistics.md`, *Bodies*): a
//! plate's shell or a zone that lies within the stretch of tissue a round has ahead is met
//! there (the round leaves an arm inside the shell of a side plate over the abdomen), a zone
//! wholly inside another along the way is entered, every stretch is paid for once, and what
//! a round's fragments have is either left in the zones they went through or carried out of
//! them, never lost. The helpers are this file's own, so it merges with the other files of
//! the body work.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_math::Portable;
use gamecraft_sim::{Event, EventKind, Sim};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Fragmentation, Health, HitZone, HitZones,
    Launcher, Material, Plate, PlateFacing, PlateSides, Plates, World,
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

/// Someone at `position`, facing north: the default zones under `zones`, with `plates` over
/// them.
fn add_body(w: &mut World, zones: Vec<gamecraft_world::HitZone>, plates: Vec<Plate>) -> EntityId {
    w.add_entity(EntityDraft {
        name: "Target".into(),
        position: [0.0, 0.0, 0.0],
        components: vec![
            Component::Character(Character::default()),
            Component::Health(Health::default()),
            Component::HitZones(HitZones { zones }),
            Component::Plates(Plates { plates }),
        ],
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

/// The yaw of a round that travels west, from the body's right to its left (`yaw_forward`).
const SIDE: f64 = 90.0;

/// The abdomen is a sphere 34.2 cm wide, centred 1.152 m over the feet on the body's axis: at
/// 1.15 m its outline reaches out to x 0.171, where the right arm runs from x 0.270 to x 0.162
/// and the left arm from x -0.162 to x -0.270. So a round from the side leaves the arm 9 mm
/// inside the abdomen's outline, after crossing it.
const ABDOMEN_M: f64 = 1.15;

/// At 1.25 m the abdomen's circle (the sphere 34.2 cm wide, centred 1.152 m) reaches out to
/// x 0.140 and the thorax's (a sphere 37.8 cm wide, centred 1.404 m) to x 0.110; the arm's
/// outline is the same as at any height from 0.846 m up, so the round leaves it at x 0.162,
/// 2.2 cm outside the abdomen.
const THORAX_EDGE_M: f64 = 1.25;

/// How far out the circle of a sphere of `radius_m` centred `centre_m` over the feet reaches
/// at the height `at_m`.
fn half_width(centre_m: f64, radius_m: f64, at_m: f64) -> f64 {
    (radius_m * radius_m - (at_m - centre_m) * (at_m - centre_m)).sqrt()
}

/// A gun 10 m east of the origin that fires west ([`SIDE`]), from `height`: a level round
/// along the body's right-to-left line at that height.
fn side_gun(w: &mut World, launcher: Launcher, height: f64) -> EntityId {
    add_gun(w, [10.0, 0.0, 0.0], launcher, height)
}

/// Starts, fires one round from `gun` along `yaw_deg`, level, and steps until its flight
/// ends: every event, in order.
fn shoot(w: World, gun: EntityId, yaw_deg: f64) -> (Sim, Vec<Event>) {
    let mut sim = Sim::new(w).unwrap();
    sim.fire(gun, Some(yaw_deg), Some(0.0)).unwrap();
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

/// `a` is `b` to within a billionth of it.
fn nearly(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-9 * b.abs().max(1.0)
}

/// A `penetrate`: its zone or material, where it went in and came out, how long the way was,
/// and the energy it had going in and coming out.
#[derive(Clone, Debug, PartialEq)]
struct Through {
    zone: Option<String>,
    material: Option<String>,
    point: [f64; 3],
    exit: [f64; 3],
    thickness_m: f64,
    entry_j: f64,
    out_j: f64,
}

fn through(kind: &EventKind) -> Through {
    let EventKind::Penetrate {
        zone,
        material,
        point,
        exit,
        thickness_m,
        entry_energy_j,
        energy_j,
        ..
    } = kind
    else {
        panic!("{kind:?}")
    };
    Through {
        zone: zone.clone(),
        material: material.clone(),
        point: *point,
        exit: *exit,
        thickness_m: *thickness_m,
        entry_j: *entry_energy_j,
        out_j: *energy_j,
    }
}

fn throughs(events: &[Event]) -> Vec<Through> {
    of_kind(events, "penetrate")
        .iter()
        .map(|e| through(&e.kind))
        .collect()
}

/// The `hit` at the end of the round: whom, in what zone or plate, where, how deep, with what
/// energy.
#[derive(Clone, Debug)]
struct Stop {
    target: Option<EntityId>,
    zone: Option<String>,
    plate: Option<String>,
    point: [f64; 3],
    depth_m: Option<f64>,
    energy_j: f64,
}

fn stop(events: &[Event]) -> Stop {
    let EventKind::Hit {
        target,
        zone,
        plate,
        point,
        depth_m,
        energy_j,
        ..
    } = one(events, "hit")
    else {
        panic!("{:?}", names(events))
    };
    Stop {
        target,
        zone,
        plate,
        point,
        depth_m,
        energy_j,
    }
}

/// Side plates of `material` and `thickness_m` over the abdomen's flanks.
fn side_plates(material: &str, thickness_m: f64) -> Vec<Plate> {
    vec![a_plate(
        "abdomen",
        [PlateFacing::Left, PlateFacing::Right],
        material,
        thickness_m,
    )]
}

/// The energy the round has after `path_m` of the arm, of its 60 cm of depth in (at 1.15 m
/// it meets the abdomen's outline 9.9 cm in): what a side plate over the abdomen's flank is
/// met with by a round that comes out of the arm.
fn energy_at_the_flank(entry_j: f64, path_m: f64) -> f64 {
    entry_j * (1.0 - path_m / 0.6)
}

#[test]
fn a_steel_side_plate_over_the_abdomen_stops_a_round_that_comes_out_of_the_arm() {
    let mut w = range();
    let gun = side_gun(&mut w, m855(Some(0.6)), ABDOMEN_M);
    let target = add_body(&mut w, Vec::new(), side_plates("sheet_steel", 0.00635));
    let (sim, events) = shoot(w, gun, SIDE);
    assert_eq!(
        names(&events),
        ["penetrate", "hit"],
        "the arm is paid up to the plate's shell, and the plate stops the round"
    );
    let [arm] = &throughs(&events)[..] else {
        panic!("{events:?}")
    };
    assert_eq!(arm.zone.as_deref(), Some("arm_right"));
    // 9.9 cm of arm: from x 0.270 to where the round crosses the abdomen's outline, x 0.171
    // (a hair less: the round fell half a millimetre over the ten metres).
    let flank_x = half_width(1.152, 0.171, arm.point[1]);
    assert!(close(arm.thickness_m, 0.270 - flank_x, 1e-6), "{arm:?}");
    assert!(
        close(arm.point[0], 0.270, 1e-6) && close(arm.exit[0], flank_x, 1e-6),
        "{arm:?}"
    );
    assert!(
        nearly(arm.out_j, energy_at_the_flank(arm.entry_j, arm.thickness_m)),
        "{arm:?}"
    );
    let stop = stop(&events);
    assert_eq!(stop.target, Some(target));
    assert_eq!(
        (stop.zone.as_deref(), stop.plate.as_deref()),
        (Some("abdomen"), Some("sheet_steel")),
        "stopped by the plate over the abdomen"
    );
    // Met where it crossed the shell, with what the arm let go.
    assert!(close(stop.point[0], arm.exit[0], 1e-9), "{stop:?} {arm:?}");
    assert_eq!(stop.energy_j, arm.out_j, "the energy it met the plate with");
    // 6.35 mm of hard steel against what the round has there: it stops 6.06 mm in (the
    // energy per front over the resistance, with the penetrator's share).
    let e_mm2 = stop.energy_j * 0.6 / (core::f64::consts::FRAC_PI_4 * 5.7 * 5.7);
    assert!(
        stop.depth_m
            .is_some_and(|d| close(d, e_mm2 / 5400.0, 1e-6) && d < 0.00635),
        "{stop:?}"
    );
    // The arm loses the share of its depth spent there; the plate's blow is a tenth of what
    // the round would have done the abdomen, with the abdomen's share; no zone rule.
    let limbs = sim.body(target).unwrap().limbs;
    assert!(
        close(limbs.arm_right, 1.0 - arm.thickness_m / 0.6, 1e-9),
        "{limbs:?}"
    );
    assert_eq!(
        (limbs.arm_left, limbs.leg_left, limbs.leg_right),
        (1.0, 1.0, 1.0)
    );
    let h = health(&sim, target);
    assert!(
        nearly(
            h,
            100.0 - 0.05 * ((arm.entry_j - arm.out_j) * 0.6 + stop.energy_j * 0.1 * 0.9)
        ),
        "{h}"
    );
    eprintln!(
        "STEEL through the arm: in {} J, at the plate {} J, health {h}, steel depth {:?}",
        arm.entry_j, stop.energy_j, stop.depth_m
    );
    assert!(h > 80.0 && h < 90.0, "{h}");
    assert!(sim.projectiles().is_empty());
}

#[test]
fn a_ceramic_side_plate_over_the_abdomen_stops_a_round_that_comes_out_of_the_arm() {
    let mut w = range();
    let gun = side_gun(&mut w, m855(Some(0.6)), ABDOMEN_M);
    let target = add_body(&mut w, Vec::new(), side_plates("ceramic_plate", 0.02));
    let (sim, events) = shoot(w, gun, SIDE);
    assert_eq!(names(&events), ["penetrate", "hit"], "{:?}", names(&events));
    let [arm] = &throughs(&events)[..] else {
        panic!("{events:?}")
    };
    assert_eq!(arm.zone.as_deref(), Some("arm_right"));
    // The same 9.9 cm of arm, whatever the plate over the abdomen is made of.
    let flank_x = half_width(1.152, 0.171, arm.point[1]);
    assert!(close(arm.thickness_m, 0.270 - flank_x, 1e-6), "{arm:?}");
    assert!(
        close(arm.point[0], 0.270, 1e-6) && close(arm.exit[0], flank_x, 1e-6),
        "{arm:?}"
    );
    assert!(
        nearly(arm.out_j, energy_at_the_flank(arm.entry_j, arm.thickness_m)),
        "{arm:?}"
    );
    let stop = stop(&events);
    assert_eq!(stop.target, Some(target));
    assert_eq!(
        (stop.zone.as_deref(), stop.plate.as_deref()),
        (Some("abdomen"), Some("ceramic_plate"))
    );
    assert!(close(stop.point[0], arm.exit[0], 1e-9), "{stop:?} {arm:?}");
    assert_eq!(stop.energy_j, arm.out_j);
    // 20 mm of ceramic: 6.55 mm in.
    let e_mm2 = stop.energy_j * 0.6 / (core::f64::consts::FRAC_PI_4 * 5.7 * 5.7);
    assert!(
        stop.depth_m
            .is_some_and(|d| close(d, e_mm2 / 5000.0, 1e-6) && d < 0.02),
        "{stop:?}"
    );
    let limbs = sim.body(target).unwrap().limbs;
    assert!(
        close(limbs.arm_right, 1.0 - arm.thickness_m / 0.6, 1e-9),
        "{limbs:?}"
    );
    let h = health(&sim, target);
    assert!(
        nearly(
            h,
            100.0 - 0.05 * ((arm.entry_j - arm.out_j) * 0.6 + stop.energy_j * 0.1 * 0.9)
        ),
        "{h}"
    );
    eprintln!(
        "CERAMIC through the arm: in {} J, at the plate {} J, health {h}, ceramic depth {:?}",
        arm.entry_j, stop.energy_j, stop.depth_m
    );
    assert!(sim.projectiles().is_empty());
}

/**
 * The pins of `a_shot_from_30_degrees_that_passes_beside_the_arm_meets_the_plate_as_it_always_did`
 * on the walk before it met a plate within a zone's chord (`f570a8e`, 2026-12-01): the round
 * goes through the 6.35 mm steel side plate and through the abdomen and on into the ground.
 * The same shot gives the same three numbers to a billionth after the change. The health is of
 * 2026-12-23 (94.77367569610031 before): the plate turns the round by a draw of its shooter and
 * shot number, no longer of its id, so its way through the abdomen is another by a hair.
 */
const BESIDE_IN_J: f64 = 1670.144336332282;
const BESIDE_PLATE_OUT_J: f64 = 211.64114315530438;
const BESIDE_HEALTH: f64 = 94.77366785364359;

#[test]
fn a_shot_from_30_degrees_that_passes_beside_the_arm_meets_the_plate_as_it_always_did() {
    let mut w = range();
    // From 30 degrees off the body's right, 10 m away, through the origin: the round passes
    // the right arm 10.8 cm beside its axis (the arm is 5.4 cm wide) and meets the abdomen's
    // plate from outside its shell, on the right flank.
    let gun = add_gun(
        &mut w,
        [
            10.0 * 30.0_f64.to_radians().pcos(),
            0.0,
            10.0 * 30.0_f64.to_radians().psin(),
        ],
        m855(Some(0.6)),
        ABDOMEN_M,
    );
    let target = add_body(&mut w, Vec::new(), side_plates("sheet_steel", 0.00635));
    let (sim, events) = shoot(w, gun, 60.0);
    assert_eq!(
        names(&events),
        ["penetrate", "penetrate", "hit"],
        "{:?}",
        names(&events)
    );
    let z = throughs(&events);
    let [plate, belly] = &z[..2] else {
        panic!("{z:?}")
    };
    assert_eq!(
        (plate.material.as_deref(), plate.zone.as_deref()),
        (Some("sheet_steel"), Some("abdomen")),
        "the plate is met first, over the abdomen"
    );
    assert!(close(plate.thickness_m, 0.00635, 1e-6), "{plate:?}");
    assert_eq!(
        (belly.material.as_deref(), belly.zone.as_deref()),
        (None, Some("abdomen"))
    );
    assert_eq!(belly.entry_j, plate.out_j);
    // The round goes on from the plate's far side into the abdomen, shrunk by the plate, and
    // out of it: along the way at 30 degrees the outline reaches 0.1646 * cos 30 out in x.
    let outline = (0.171 - 0.00635) * 30.0_f64.to_radians().pcos();
    assert!(
        close(plate.point[0], 0.171 * 30.0_f64.to_radians().pcos(), 1e-3),
        "{plate:?}"
    );
    assert!(close(belly.point[0], outline, 1e-4), "{belly:?}");
    assert!(close(belly.exit[0], -outline, 1e-4), "{belly:?}");
    assert_eq!(stop(&events).target, None);
    let limbs = sim.body(target).unwrap().limbs;
    assert_eq!(limbs, gamecraft_sim::Limbs::default(), "no limb is touched");
    let h = health(&sim, target);
    let in_j = plate.entry_j;
    eprintln!(
        "BESIDE: in {in_j} J, plate out {} J, abdomen out {} J, health {h}",
        plate.out_j, belly.out_j
    );
    assert!(nearly(in_j, BESIDE_IN_J), "{in_j}");
    assert!(nearly(plate.out_j, BESIDE_PLATE_OUT_J), "{}", plate.out_j);
    assert!(nearly(h, BESIDE_HEALTH), "{h}");
}

#[test]
fn a_plate_over_the_thorax_is_met_inside_the_abdomen_s_chord() {
    let mut w = range();
    // At 1.25 m the round leaves the arm at x 0.162, 2.2 cm outside the abdomen, goes on
    // through the capsule and is entered in the abdomen at its outline (x 0.140); the thorax's
    // plate shell (x 0.110) lies 3 cm on, inside the abdomen's chord, and the round stops in
    // the plate without ever being in the thorax.
    let gun = side_gun(&mut w, m855(Some(0.6)), THORAX_EDGE_M);
    let target = add_body(
        &mut w,
        Vec::new(),
        vec![a_plate(
            "thorax",
            [PlateFacing::Left, PlateFacing::Right],
            "ceramic_plate",
            0.02,
        )],
    );
    let (sim, events) = shoot(w, gun, SIDE);
    assert_eq!(
        names(&events),
        ["penetrate", "penetrate", "hit"],
        "{:?}",
        names(&events)
    );
    let z = throughs(&events);
    let [arm, belly] = &z[..2] else {
        panic!("{z:?}")
    };
    assert_eq!(
        (arm.zone.as_deref(), belly.zone.as_deref()),
        (Some("arm_right"), Some("abdomen"))
    );
    // The whole 10.8 cm of the arm; then 2.2 cm of the capsule that no zone holds, where it
    // loses nothing; then the abdomen from its outline to the thorax's plate's shell.
    // (At the height the round has there: it fell half a millimetre over the ten metres.)
    let belly_x = half_width(1.152, 0.171, belly.point[1]);
    let thorax_x = half_width(1.404, 0.189, belly.exit[1]);
    assert!(close(arm.thickness_m, 0.108, 1e-6), "{arm:?}");
    assert!(close(arm.exit[0], 0.162, 1e-6), "{arm:?}");
    assert!(close(belly.point[0], belly_x, 1e-6), "{belly:?}");
    assert!(close(belly.exit[0], thorax_x, 1e-6), "{belly:?}");
    assert!(
        close(belly.thickness_m, belly_x - thorax_x, 1e-6),
        "{belly:?}"
    );
    assert_eq!(
        belly.entry_j, arm.out_j,
        "no tissue between the arm and the abdomen"
    );
    let stop = stop(&events);
    assert_eq!(stop.target, Some(target));
    assert_eq!(
        (stop.zone.as_deref(), stop.plate.as_deref()),
        (Some("thorax"), Some("ceramic_plate")),
        "stopped by the plate over the thorax"
    );
    assert!(
        close(stop.point[0], belly.exit[0], 1e-9),
        "{stop:?} {belly:?}"
    );
    assert_eq!(stop.energy_j, belly.out_j);
    // The abdomen took the share of its piece of the depth the round had left.
    assert!(
        nearly(
            (belly.entry_j - belly.out_j) / belly.entry_j,
            belly.thickness_m / (0.6 - 0.108)
        ),
        "{belly:?}"
    );
    let limbs = sim.body(target).unwrap().limbs;
    assert!(close(limbs.arm_right, 1.0 - 0.108 / 0.6, 2e-6), "{limbs:?}");
    assert_eq!(limbs.arm_left, 1.0, "the other arm is not reached");
    let h = health(&sim, target);
    assert!(
        nearly(
            h,
            100.0
                - 0.05
                    * ((arm.entry_j - arm.out_j) * 0.6
                        + (belly.entry_j - belly.out_j) * 0.9
                        + stop.energy_j * 0.1)
        ),
        "{h}"
    );
    eprintln!(
        "THORAX EDGE: in {} J, abdomen in {} J, at the plate {} J, health {h}, depth {:?}",
        arm.entry_j, belly.entry_j, stop.energy_j, stop.depth_m
    );
    assert!(h > 70.0 && h < 85.0, "{h}");
    assert!(sim.projectiles().is_empty());
}

/// Someone at `position`, facing north: the default zones under `zones`, with `plates` over
/// them.
fn add_body_at(
    w: &mut World,
    position: [f64; 3],
    zones: Vec<gamecraft_world::HitZone>,
    plates: Vec<Plate>,
) -> EntityId {
    w.add_entity(EntityDraft {
        name: "Target".into(),
        position,
        components: vec![
            Component::Character(Character::default()),
            Component::Health(Health::default()),
            Component::HitZones(HitZones { zones }),
            Component::Plates(Plates { plates }),
        ],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// A zone that is one sphere of `radius_m`, centred `centre_m` over the feet and `offset`
/// of the body's radius (0.3 m) to the body's right: a band of 2 cm about the centre is
/// shorter than the sphere is wide, so the zone is a sphere at the middle of the band.
fn a_sphere(
    name: &str,
    centre_m: f64,
    offset: f64,
    radius_m: f64,
    down_above_j: Option<f64>,
) -> gamecraft_world::HitZone {
    gamecraft_world::HitZone {
        name: name.into(),
        from: (centre_m - 0.01) / 1.8,
        to: (centre_m + 0.01) / 1.8,
        radius: radius_m / 0.3,
        offset,
        damage: 1.0,
        down_above_j,
        ..gamecraft_world::HitZone::default()
    }
}

/// The thorax is a sphere 37.8 cm wide, centred 1.404 m over the feet and on the body's axis.
const THORAX_CENTRE_M: f64 = 1.404;

/// Where the legs meet, 0.45 m over the feet: the legs are 24 cm wide there, their axes 21 cm
/// apart, so the right one reaches from x -0.015 to x 0.225.
const LUMP_M: f64 = 0.45;

#[test]
fn a_small_zone_inside_the_thorax_is_entered_through_its_middle_and_downs_the_character() {
    let mut w = range();
    // Straight in from the front at the thorax's centre: a sphere 6 cm wide there is entered
    // 15.9 cm into the thorax and left 6 cm on, 15.9 cm before the thorax's far side.
    let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.6)), THORAX_CENTRE_M);
    let target = add_body_at(
        &mut w,
        [0.0, 0.0, -10.0],
        vec![a_sphere("node", THORAX_CENTRE_M, 0.0, 0.03, Some(1.0))],
        Vec::new(),
    );
    let (sim, events) = shoot(w, gun, 0.0);
    assert_eq!(
        names(&events),
        ["penetrate", "penetrate", "penetrate", "down", "hit"],
        "{:?}",
        names(&events)
    );
    let z = throughs(&events);
    let [before, node, after] = &z[..3] else {
        panic!("{z:?}")
    };
    assert_eq!(
        (
            before.zone.as_deref(),
            node.zone.as_deref(),
            after.zone.as_deref()
        ),
        (Some("thorax"), Some("node"), Some("thorax")),
        "outer, inner, outer"
    );
    assert!(
        close(before.thickness_m, 0.159, 2e-5)
            && close(node.thickness_m, 0.06, 2e-5)
            && close(after.thickness_m, 0.159, 2e-5),
        "{z:?}"
    );
    assert_eq!(
        (node.point, after.point),
        (before.exit, node.exit),
        "each entered to the bit where the one before left"
    );
    assert_eq!((node.entry_j, after.entry_j), (before.out_j, node.out_j));
    // Each piece takes the share of its path of the depth the round has left there.
    assert!(
        nearly(
            (before.entry_j - before.out_j) / before.entry_j,
            before.thickness_m / 0.6
        ),
        "{before:?}"
    );
    assert!(
        nearly(
            (node.entry_j - node.out_j) / node.entry_j,
            node.thickness_m / (0.6 - before.thickness_m)
        ),
        "{node:?}"
    );
    assert!(
        nearly(
            (after.entry_j - after.out_j) / after.entry_j,
            after.thickness_m / (0.6 - before.thickness_m - node.thickness_m)
        ),
        "{after:?}"
    );
    // The zone took well over its joule: the character is down, by that zone.
    assert!(node.entry_j - node.out_j > 100.0, "{node:?}");
    let EventKind::Down {
        target: down, zone, ..
    } = one(&events, "down")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!((down, zone.as_deref()), (target, Some("node")));
    assert_eq!(health(&sim, target), 0.0);
    eprintln!(
        "NODE: in {} J, at the zone {} J, out of it {} J, out of the thorax {} J, {} J in the zone",
        before.entry_j,
        node.entry_j,
        node.out_j,
        after.out_j,
        node.entry_j - node.out_j
    );
    assert_eq!(
        stop(&events).target,
        None,
        "the round went on into the ground"
    );
    assert!(sim.projectiles().is_empty());
}

#[test]
fn a_zone_with_the_thorax_s_own_shape_is_entered_once_the_first_in_the_body() {
    let play = |zones: Vec<gamecraft_world::HitZone>| {
        let mut w = range();
        let gun = add_gun(&mut w, [0.0, 0.0, 0.0], m855(Some(0.6)), THORAX_CENTRE_M);
        let target = add_body_at(&mut w, [0.0, 0.0, -10.0], zones, Vec::new());
        let (sim, events) = shoot(w, gun, 0.0);
        (
            serde_json::to_string(&events).unwrap(),
            health(&sim, target),
        )
    };
    // A second zone with the thorax's own shape, that counts five times over and downs at a
    // joule: it is never entered, so it changes no event and no health.
    let twin = gamecraft_world::HitZone {
        name: "thorax_copy".into(),
        damage: 5.0,
        down_above_j: Some(1.0),
        ..gamecraft_world::HitZone::defaults()[1].clone()
    };
    assert_eq!(play(vec![twin]), play(Vec::new()));
}

#[test]
fn of_two_zones_of_one_shape_inside_a_leg_the_one_first_in_the_body_is_entered_and_only_it() {
    let play = |listed: [&str; 2]| {
        let mut w = range();
        let gun = side_gun(&mut w, m855(Some(0.6)), LUMP_M);
        // Two spheres 12 cm wide on the right leg's axis where the legs are capsules: the
        // leg reaches from x -0.015 to x 0.225 and the spheres from x 0.045 to x 0.165, so
        // a round from the side is in the leg, then in the sphere listed first, then in the
        // leg again to its far side. The left leg (x 0.015 to x -0.225) is entered 3 cm
        // before that, inside the right leg's chord, but the round leaves the right leg
        // first: it is entered where the round leaves the right leg, as it always was.
        // (The round fell half a millimetre over the ten metres: the chords are within
        // 2e-5 of these numbers.)
        let _target = add_body_at(
            &mut w,
            [0.0, 0.0, 0.0],
            vec![
                a_sphere(listed[0], LUMP_M, 0.35, 0.06, None),
                a_sphere(listed[1], LUMP_M, 0.35, 0.06, None),
            ],
            Vec::new(),
        );
        let (_sim, events) = shoot(w, gun, SIDE);
        throughs(&events)
    };
    let first = play(["lump_b", "lump_a"]);
    assert_eq!(
        first.iter().map(|t| t.zone.as_deref()).collect::<Vec<_>>(),
        [
            Some("leg_right"),
            Some("lump_b"),
            Some("leg_right"),
            Some("leg_left")
        ],
        "{first:?}"
    );
    assert!(
        close(first[0].thickness_m, 0.06, 2e-5)
            && close(first[1].thickness_m, 0.12, 2e-5)
            && close(first[2].thickness_m, 0.06, 2e-5)
            && close(first[3].thickness_m, 0.21, 2e-5),
        "{first:?}"
    );
    assert!(
        first[1].point == first[0].exit
            && first[2].point == first[1].exit
            && first[3].point == first[2].exit,
        "each entered to the bit where the one before left: {first:?}"
    );
    assert!(
        nearly(
            (first[0].entry_j - first[0].out_j) / first[0].entry_j,
            first[0].thickness_m / 0.6
        ) && nearly(
            (first[1].entry_j - first[1].out_j) / first[1].entry_j,
            first[1].thickness_m / (0.6 - first[0].thickness_m)
        ) && nearly(
            (first[2].entry_j - first[2].out_j) / first[2].entry_j,
            first[2].thickness_m / (0.6 - first[0].thickness_m - first[1].thickness_m)
        ),
        "each piece by the depth rule: {first:?}"
    );
    let second = play(["lump_a", "lump_b"]);
    assert_eq!(
        second.iter().map(|t| t.zone.as_deref()).collect::<Vec<_>>(),
        [
            Some("leg_right"),
            Some("lump_a"),
            Some("leg_right"),
            Some("leg_left")
        ],
        "{second:?}"
    );
    let mut a = first.clone();
    let mut b = second.clone();
    for t in a.iter_mut().chain(b.iter_mut()) {
        t.zone = None;
    }
    assert_eq!(
        a, b,
        "the same pieces of tissue, whatever the zone is called"
    );
}

/// An M855 ([`m855`]) that always breaks up (a rifle's speed at 10 m) after `after_depth_m` of
/// tissue into `fragments` fragments that go `fragment_depth_m` deep in a cone whose half
/// angle is 45 degrees ([`WIDE`]; `spread_m` is the sine of it times the depth) or a
/// micrometre wide ([`STRAIGHT`]); the point keeps `point_share` of the energy.
fn m855_breaking(
    after_depth_m: f64,
    fragments: u32,
    point_share: f64,
    fragment_depth_m: f64,
    cone: fn(f64) -> f64,
) -> Launcher {
    Launcher {
        fragmentation: Some(Fragmentation {
            reliable_above_mps: 850.0,
            none_below_mps: 700.0,
            after_depth_m,
            fragments,
            point_share,
            spread_m: cone(fragment_depth_m),
            fragment_depth_m,
        }),
        ..m855(Some(0.6))
    }
}

/// A cone of fragments 45 degrees wide: `spread_m` is the sine of the half angle times the
/// depth (the walk makes the turn's tangent of that sine).
const WIDE: fn(f64) -> f64 = |depth: f64| depth * 45.0_f64.to_radians().psin();
/// A cone a micrometre wide: the fragments go straight on.
const STRAIGHT: fn(f64) -> f64 = |_: f64| 1e-6;

/// The default zones, each counting what it took once over (the arms 0.6 by default): the
/// health then says, to the joule, what all the zones took together.
fn every_zone_counts_once() -> Vec<HitZone> {
    HitZone::defaults()
        .into_iter()
        .map(|mut zone| {
            zone.damage = 1.0;
            zone
        })
        .collect()
}

/// What the round's point left in the body of `target` from where it broke: what its
/// `penetrate` events after the `fragment` say each zone took, and what its `hit` left there
/// when it stopped in the body (a `hit` elsewhere, as the ground's, leaves nothing in it).
fn point_left(events: &[Event], after: usize, target: EntityId) -> f64 {
    events
        .iter()
        .skip(after)
        .filter(|e| e.kind.target() == Some(target))
        .filter_map(|e| match &e.kind {
            EventKind::Penetrate {
                entry_energy_j,
                energy_j,
                ..
            } => Some(entry_energy_j - energy_j),
            EventKind::Hit { energy_j, .. } => Some(*energy_j),
            _ => None,
        })
        .sum()
}

/// A round from the side at 1.15 m that breaks 1 cm into the right arm (x 0.260): the
/// fragments go 12 cm deep in a cone 45 degrees wide, through the arm and on into the abdomen,
/// or out of the arm's side into a part of the capsule no zone holds. Returns the health, the
/// events and the place of the `fragment` event.
fn shoot_breaking(fragments: u32) -> (f64, Vec<Event>, usize) {
    let mut w = range();
    let gun = side_gun(
        &mut w,
        m855_breaking(0.01, fragments, 0.6, 0.12, WIDE),
        ABDOMEN_M,
    );
    let target = add_body_at(
        &mut w,
        [0.0, 0.0, 0.0],
        every_zone_counts_once(),
        Vec::new(),
    );
    let (sim, events) = shoot(w, gun, SIDE);
    let at = events
        .iter()
        .position(|e| e.kind.name() == "fragment")
        .unwrap();
    for e in &events {
        eprintln!("{} {:?}", e.tick, e.kind);
    }
    (health(&sim, target), events, at)
}

#[test]
fn a_fragment_s_energy_is_left_in_the_zones_it_went_through_or_carried_out_of_them() {
    for fragments in [1_u32, 4] {
        let (h, events, at) = shoot_breaking(fragments);
        let EventKind::Fragment {
            zones,
            exit_j,
            entry_speed_mps,
            speed_mps,
            ..
        } = &events[at].kind
        else {
            panic!("{:?}", names(&events))
        };
        assert_eq!(zones.len(), usize::try_from(fragments).unwrap());
        assert_eq!(exit_j.len(), zones.len(), "one number per fragment");
        let m = 0.00402;
        let e_in = 0.5 * m * entry_speed_mps * entry_speed_mps;
        let e_break = 0.5 * m * speed_mps * speed_mps;
        let each = 0.4 * e_break / f64::from(fragments);
        // Up to the break the arm took the share of 1 cm of the 60 cm the round had; the
        // point left what its own events say. The rest of what the health lost is what the
        // zones took of the fragments.
        let before = e_in * 0.01 / 0.6;
        let target = events[at].kind.target().unwrap();
        let point = point_left(&events, at + 1, target);
        let taken = (100.0 - h) / 0.05 - before - point;
        let carried: f64 = exit_j.iter().sum();
        eprintln!(
            "FRAGMENTS {fragments}: in {e_in} J, at the break {e_break} J, each {each} J; before \
             {before}, point {point}, zones took of the fragments {taken}, carried out {carried}, \
             of {}: zones {zones:?}, exit_j {exit_j:?}",
            f64::from(fragments) * each
        );
        assert!(
            zones
                .iter()
                .all(|z| z.first().is_some_and(|n| n == "arm_right"))
        );
        // One that went on into the abdomen (33 cm wide: more than its 12 cm) left all it
        // had there; what the zones took and what was carried out is all they had.
        for (through, out) in zones.iter().zip(exit_j) {
            if through.len() == 2 {
                assert_eq!(
                    (through[0].as_str(), through[1].as_str()),
                    ("arm_right", "abdomen")
                );
                assert_eq!(*out, 0.0, "{through:?} ran out of depth in the abdomen");
            }
            assert!(*out >= 0.0 && *out <= each, "{out}");
        }
        assert!(
            nearly(taken + carried, f64::from(fragments) * each),
            "{fragments} fragments: the zones took {taken} J and they carried out {carried} J, \
             of {}",
            f64::from(fragments) * each
        );
        if fragments == 1 {
            // The one fragment (a seeded turn) leaves the arm's side after 7.73 cm, into a
            // part of the capsule no zone holds, and carries the rest out: 233.69 J, which
            // the walk before lost. (8.27 cm and 204.39 J until 2026-12-23, when the turn was
            // drawn by the round's id and not by its shooter and shot number.)
            assert_eq!(zones[0], ["arm_right"]);
            assert!(nearly(exit_j[0], 233.69394028154642), "{exit_j:?}");
        }
    }
}
/// Where the three spheres
const BALL_M: f64 = 0.495;

/// Three spheres over the legs' band, as `zones_overlap.rs` has them: the right one (x -0.06
/// to 0.24) ends inside two others, the left one (x -0.24 to 0.06, listed after the pelvis in
/// the body) and a wider pelvis (x -0.27 to 0.09, listed first). Where the round leaves the
/// right one it is in all three.
fn three_balls() -> Vec<HitZone> {
    vec![
        a_sphere("pelvis", BALL_M, -0.3, 0.18, None),
        a_sphere("leg_left", BALL_M, -0.3, 0.15, None),
        a_sphere("leg_right", BALL_M, 0.3, 0.15, None),
    ]
}

#[test]
fn a_point_and_the_fragments_that_start_inside_zones_take_them_by_the_one_they_leave_first() {
    let mut w = range();
    // The round breaks 20 cm into the right sphere (x 0.04), where all three hold it, into
    // fragments that go straight on, 20 cm deep: the right sphere ends 10 cm on, then the left
    // one, which the round leaves before the pelvis, takes the last 10 cm.
    let gun = side_gun(&mut w, m855_breaking(0.20, 4, 0.6, 0.20, STRAIGHT), BALL_M);
    let target = add_body_at(&mut w, [0.0, 0.0, 0.0], three_balls(), Vec::new());
    let (sim, events) = shoot(w, gun, SIDE);
    let at = events
        .iter()
        .position(|e| e.kind.name() == "fragment")
        .unwrap();
    let EventKind::Fragment {
        zones,
        exit_j,
        speed_mps,
        ..
    } = &events[at].kind
    else {
        panic!("{:?}", names(&events))
    };
    eprintln!(
        "AT THE BREAK {zones:?} exit_j {exit_j:?}; point {:?}; events {:?}",
        throughs(&events),
        names(&events)
    );
    assert_eq!(
        names(&events),
        ["fragment", "penetrate", "penetrate", "penetrate", "hit"],
        "{:?}",
        names(&events)
    );
    assert_eq!(
        zones.as_slice(),
        vec![vec!["leg_right".to_string(), "leg_left".to_string()]; 4].as_slice(),
        "every fragment takes the spheres by the one it leaves first, not by the body's order"
    );
    assert!(exit_j.iter().all(|j| *j == 0.0), "{exit_j:?}");
    // The point goes on by the same rule: the right sphere's last 10 cm, the left one's 18,
    // the pelvis's 3, each entered where the one before left, then out of the body.
    let z = throughs(&events);
    let walked: Vec<&str> = z.iter().filter_map(|t| t.zone.as_deref()).collect();
    assert_eq!(walked, ["leg_right", "leg_left", "pelvis"], "{z:?}");
    let thicknesses: Vec<f64> = z.iter().map(|t| t.thickness_m).collect();
    assert!(
        close(thicknesses[0], 0.10, 2e-5)
            && close(thicknesses[1], 0.18, 2e-5)
            && close(thicknesses[2], 0.03, 2e-5),
        "{thicknesses:?}"
    );
    for pair in z.windows(2) {
        assert_eq!(pair[1].point, pair[0].exit, "{pair:?}");
        assert_eq!(pair[1].entry_j, pair[0].out_j, "{pair:?}");
    }
    assert_eq!(stop(&events).target, None, "the point left the body");
    // The energies: up to the break the right sphere took the share of 20 cm of the 60 cm
    // the round had; the fragments left all they had; the point left what its events say.
    let e_break = 0.5 * 0.00402 * speed_mps * speed_mps;
    let e_in = e_break * 1.5;
    let before = e_in * 0.20 / 0.6;
    let fragments = 0.4 * e_break;
    let point: f64 = z.iter().map(|t| t.entry_j - t.out_j).sum();
    let h = health(&sim, target);
    eprintln!(
        "BALLS: in {e_in} J, at the break {e_break} J, before {before}, fragments \
         {fragments}, point {point}, health {h}"
    );
    assert!(
        nearly(z[0].entry_j, 0.6 * e_break),
        "{} {}",
        z[0].entry_j,
        e_break
    );
    assert!(
        nearly(h, 100.0 - 0.05 * (before + fragments + point)),
        "{h}"
    );
    assert!(sim.projectiles().is_empty());
}
