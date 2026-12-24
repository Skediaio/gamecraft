//! Zones that overlap (`docs/design/ballistics.md`, *Bodies*): the arms hang over the trunk, so a
//! round from the side leaves an arm already inside the abdomen. The walk is in one zone at a
//! time; a round that leaves a zone inside another is entered in that one where it leaves the
//! first (its entry is that point, its chord runs to the zone's own exit), so every stretch of
//! the way is paid for once, in the order the round leaves the zones. Zones that do not overlap
//! give the events and the numbers they always did.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::{Event, EventKind, Sim};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Fragmentation, Health, HitZone, HitZones,
    Launcher, World,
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

/// An M193 (55 gr) at 900 m/s with 25 cm of depth in tissue that breaks up as `block` says.
fn m193(block: Fragmentation) -> Launcher {
    Launcher {
        muzzle_velocity_mps: 900.0,
        mass_kg: 0.00356,
        ballistic_coefficient: 107.0,
        tissue_depth_m: Some(0.25),
        parts: None,
        ejects: None,
        drops: None,
        fragmentation: Some(block),
        ..m855(Some(0.25))
    }
}

/// A round that always breaks (at any rifle speed) after `after_depth_m` of tissue, into four
/// fragments that go 8 cm deep in a cone `spread_m` wide; the point keeps 0.6 of the energy.
fn block(after_depth_m: f64, spread_m: f64) -> Fragmentation {
    Fragmentation {
        reliable_above_mps: 823.0,
        none_below_mps: 762.0,
        after_depth_m,
        fragments: 4,
        point_share: 0.6,
        spread_m,
        fragment_depth_m: 0.08,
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

/// Someone at `position`, facing north, with hit zones: the defaults under `zones`.
fn add_body(w: &mut World, position: [f64; 3], zones: Vec<HitZone>) -> EntityId {
    w.add_entity(EntityDraft {
        name: "Target".into(),
        position,
        components: vec![
            Component::Character(Character::default()),
            Component::Health(Health::default()),
            Component::HitZones(HitZones { zones }),
        ],
        ..EntityDraft::default()
    })
    .unwrap()
}

/// The yaw of a round that travels west, from the body's right to its left (`yaw_forward`).
const SIDE: f64 = 90.0;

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

/// Every `penetrate` of the body, in order.
fn penetrations(events: &[Event]) -> Vec<EventKind> {
    of_kind(events, "penetrate")
        .iter()
        .map(|e| e.kind.clone())
        .collect()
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

/// `a` is `b` to within a ten-thousandth of it (for sums built from geometry known to a
/// micron).
fn within(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-4 * b.abs().max(1.0)
}

/// A `penetrate`: its zone, where it went in and came out, how long the way was, and the energy
/// it had going in and coming out.
#[derive(Clone, Debug)]
struct Through {
    zone: String,
    point: [f64; 3],
    exit: [f64; 3],
    thickness_m: f64,
    entry_j: f64,
    out_j: f64,
}

fn through(kind: &EventKind) -> Through {
    let EventKind::Penetrate {
        zone,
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
        zone: zone.clone().unwrap(),
        point: *point,
        exit: *exit,
        thickness_m: *thickness_m,
        entry_j: *entry_energy_j,
        out_j: *energy_j,
    }
}

fn throughs(events: &[Event]) -> Vec<Through> {
    penetrations(events).iter().map(through).collect()
}

/// The `hit` at the end of the round: whom, in what zone, where, how deep, with what energy.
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

/// The abdomen is a sphere 34.2 cm wide, centred 1.152 m over the feet on the body's axis: it
/// spans 0.981 m to 1.323 m, where the thorax (from 1.215 m) and the pelvis (to 1.143 m) do
/// not reach. The arms are capsules 10.8 cm wide with their axes 0.216 m beside it, from 0.792 m
/// to 1.44 m: at 1.15 m the right arm runs from x 0.270 to x 0.162 and the abdomen's circle
/// reaches out to x 0.171, so a round from the side leaves the arm 9 mm inside the abdomen, and
/// it leaves the abdomen (x -0.171) inside the left arm (x -0.162 to -0.270).
const ABDOMEN_M: f64 = 1.15;

/// The height of the spherical zones of these tests ([`ball`]): the band from 0.26 to 0.29 of
/// the body's length is 5.4 cm, shorter than their width, so each is a sphere at the band's
/// middle, 0.495 m over the feet, where no default zone but the legs lies.
const BALL_M: f64 = 0.495;

/// A spherical zone named `name` (it replaces the default of that name) at [`BALL_M`],
/// `radius` of the body's radius wide, its centre `offset` of the body's radius to the right
/// (negative: to the left). Its damage is 1.
fn ball(name: &str, radius: f64, offset: f64) -> HitZone {
    HitZone {
        name: name.into(),
        from: 0.26,
        to: 0.29,
        radius,
        offset,
        ..HitZone::default()
    }
}

#[test]
fn a_side_shot_at_abdomen_height_goes_through_the_right_arm_the_abdomen_and_the_left_arm() {
    let mut w = range();
    let gun = side_gun(&mut w, m855(Some(0.6)), ABDOMEN_M);
    let target = add_body(&mut w, [0.0, 0.0, 0.0], Vec::new());
    let (sim, events) = shoot(w, gun, SIDE);
    assert_eq!(
        names(&events),
        ["penetrate", "penetrate", "penetrate", "hit"],
        "the round goes through three zones and on into the ground"
    );
    let z = throughs(&events);
    let zones: Vec<&str> = z.iter().map(|t| t.zone.as_str()).collect();
    assert_eq!(zones, ["arm_right", "abdomen", "arm_left"]);
    let [arm, belly, other] = &z[..3] else {
        panic!("{z:?}")
    };
    // 10.8 cm of arm; the abdomen from where the arm let the round go (x 0.162) to its far
    // side (x -0.171); 9.9 cm of the other arm from where the abdomen let it go (x -0.171) to
    // its far side (x -0.270).
    assert!(close(arm.thickness_m, 0.108, 1e-6), "{arm:?}");
    assert!(close(belly.thickness_m, 0.333, 5e-5), "{belly:?}");
    assert!(close(other.thickness_m, 0.099, 5e-5), "{other:?}");
    assert!(
        close(arm.point[0], 0.270, 1e-6) && close(arm.exit[0], 0.162, 1e-6),
        "{arm:?}"
    );
    assert!(close(belly.exit[0], -0.171, 5e-5), "{belly:?}");
    assert!(
        close(other.point[0], -0.171, 5e-5) && close(other.exit[0], -0.270, 1e-6),
        "{other:?}"
    );
    // Entered where it left the one before, to the bit, and carrying what it carried out.
    assert_eq!(
        belly.point, arm.exit,
        "the abdomen is entered at the arm's exit"
    );
    assert_eq!(
        other.point, belly.exit,
        "the other arm is entered at the abdomen's exit"
    );
    assert_eq!(belly.entry_j, arm.out_j);
    assert_eq!(other.entry_j, belly.out_j);
    // Each zone takes the share of its path of the depth the round has left there (the 60 cm
    // less what the zones before took): 18 % of the 60 cm, then 0.333 of the 49.2 cm, then
    // 0.099 of the 15.9 cm.
    let share = |t: &Through| (t.entry_j - t.out_j) / t.entry_j;
    assert!(close(share(arm), 0.108 / 0.6, 2e-5), "{}", share(arm));
    assert!(
        close(share(belly), 0.333 / (0.6 - 0.108), 2e-4),
        "{}",
        share(belly)
    );
    assert!(
        close(share(other), 0.099 / (0.6 - 0.108 - 0.333), 2e-4),
        "{}",
        share(other)
    );
    // What the three took together is what the round came in with less what left the body.
    let taken =
        (arm.entry_j - arm.out_j) + (belly.entry_j - belly.out_j) + (other.entry_j - other.out_j);
    assert!(
        nearly(taken, arm.entry_j - other.out_j),
        "{taken} against {}",
        arm.entry_j - other.out_j
    );
    // The ground behind.
    assert_eq!(stop(&events).target, None, "{:?}", names(&events));
    // The arms (damage 0.6) lose the share of the depth the round had left in them spent
    // there (10.8 cm of 60, then 9.9 cm of the 15.9 that remained), the abdomen (0.9) its
    // energy; the health is what the three took.
    let limbs = sim.body(target).unwrap().limbs;
    assert!(
        close(limbs.arm_right, 1.0 - 0.108 / 0.6, 2e-6)
            && close(limbs.arm_left, 1.0 - 0.099 / (0.6 - 0.108 - 0.333), 2e-4),
        "{limbs:?}"
    );
    assert_eq!((limbs.leg_left, limbs.leg_right), (1.0, 1.0));
    let h = health(&sim, target);
    assert!(
        nearly(
            h,
            100.0
                - 0.05
                    * ((arm.entry_j - arm.out_j) * 0.6
                        + (belly.entry_j - belly.out_j) * 0.9
                        + (other.entry_j - other.out_j) * 0.6)
        ),
        "{h}"
    );
    assert!(h > 40.0 && h < 60.0, "{h}");
}

#[test]
fn a_round_that_runs_out_of_tissue_inside_the_zone_it_was_taken_into_stops_there() {
    let mut w = range();
    let gun = side_gun(&mut w, m855(Some(0.25)), ABDOMEN_M);
    let target = add_body(&mut w, [0.0, 0.0, 0.0], Vec::new());
    let (sim, events) = shoot(w, gun, SIDE);
    assert_eq!(names(&events), ["penetrate", "hit"], "{:?}", names(&events));
    let [arm] = &throughs(&events)[..] else {
        panic!("{events:?}")
    };
    assert_eq!(arm.zone, "arm_right");
    assert!(close(arm.thickness_m, 0.108, 1e-6), "{arm:?}");
    let stop = stop(&events);
    assert_eq!(stop.target, Some(target));
    assert_eq!(
        stop.zone.as_deref(),
        Some("abdomen"),
        "it stops in the abdomen"
    );
    assert_eq!(stop.plate, None);
    // The `hit` is where the round entered the zone it stopped in and how far it went on:
    // the arm's exit, and the 25 cm of depth less the arm's 10.8 cm.
    assert_eq!(stop.point, arm.exit, "entered where it left the arm");
    assert!(
        stop.depth_m.is_some_and(|d| close(d, 0.142, 2e-6)),
        "{stop:?}"
    );
    assert_eq!(
        stop.energy_j, arm.out_j,
        "it had just that left and left it all there"
    );
    // The arm took its 43 % of the depth (0.6 of the damage), the abdomen the rest (0.9).
    let limbs = sim.body(target).unwrap().limbs;
    assert!(
        close(limbs.arm_right, 1.0 - 0.108 / 0.25, 2e-6),
        "{limbs:?}"
    );
    assert_eq!(limbs.arm_left, 1.0, "the other arm is not reached");
    let h = health(&sim, target);
    assert!(
        nearly(
            h,
            100.0 - 0.05 * ((arm.entry_j - arm.out_j) * 0.6 + stop.energy_j * 0.9)
        ),
        "{h}"
    );
    assert!(h > 30.0 && h < 40.0, "{h}");
}

#[test]
fn a_round_inside_a_second_zone_when_it_leaves_the_first_is_entered_in_it_there() {
    let mut w = range();
    // Two spheres over the legs' band: the right one from x -0.06 to 0.24, the left one from
    // x -0.24 to 0.06. They overlap over 12 cm in the middle of the body.
    let zones = vec![ball("leg_right", 0.5, 0.3), ball("leg_left", 0.5, -0.3)];
    let gun = side_gun(&mut w, m855(Some(0.6)), BALL_M);
    let target = add_body(&mut w, [0.0, 0.0, 0.0], zones);
    let (sim, events) = shoot(w, gun, SIDE);
    assert_eq!(
        names(&events),
        ["penetrate", "penetrate", "hit"],
        "{:?}",
        names(&events)
    );
    let z = throughs(&events);
    let [first, second] = &z[..2] else {
        panic!("{z:?}")
    };
    assert_eq!(
        (first.zone.as_str(), second.zone.as_str()),
        ("leg_right", "leg_left"),
        "in the order met"
    );
    // 30 cm of the right one, then 18 cm of the left one from where the right one ended
    // (x -0.06) to its far side (x -0.24).
    assert!(close(first.thickness_m, 0.30, 1e-5), "{first:?}");
    assert!(
        close(first.point[0], 0.24, 1e-5) && close(first.exit[0], -0.06, 1e-5),
        "{first:?}"
    );
    assert_eq!(second.point, first.exit, "entered where it left the first");
    assert_eq!(second.entry_j, first.out_j);
    assert!(
        close(second.thickness_m, 0.18, 1e-5) && close(second.exit[0], -0.24, 1e-5),
        "{second:?}"
    );
    // Each takes the share of its path of the depth the round has left: half of the 60 cm,
    // then 18 cm of the 30 cm that remain.
    assert!(
        close((first.entry_j - first.out_j) / first.entry_j, 0.5, 2e-5),
        "{}",
        (first.entry_j - first.out_j) / first.entry_j
    );
    assert!(
        close(
            (second.entry_j - second.out_j) / second.entry_j,
            0.18 / 0.30,
            2e-5
        ),
        "{}",
        (second.entry_j - second.out_j) / second.entry_j
    );
    // Both are zones with damage 1: the health is what they took.
    let h = health(&sim, target);
    assert!(
        nearly(
            h,
            100.0 - 0.05 * ((first.entry_j - first.out_j) + (second.entry_j - second.out_j))
        ),
        "{h}"
    );
    assert_eq!(stop(&events).target, None);
}

#[test]
fn of_the_zones_that_hold_the_point_where_the_round_leaves_one_the_one_it_leaves_first_comes_first()
{
    let mut w = range();
    // The right sphere ends at x -0.06 inside two others: the left one (x -0.24 to 0.06, listed
    // after the pelvis in the body) and a wider pelvis (x -0.27 to 0.09, listed before it).
    let zones = vec![
        ball("pelvis", 0.6, -0.3),
        ball("leg_left", 0.5, -0.3),
        ball("leg_right", 0.5, 0.3),
    ];
    let gun = side_gun(&mut w, m855(Some(0.6)), BALL_M);
    let target = add_body(&mut w, [0.0, 0.0, 0.0], zones);
    let (sim, events) = shoot(w, gun, SIDE);
    assert_eq!(
        names(&events),
        ["penetrate", "penetrate", "penetrate", "hit"],
        "{:?}",
        names(&events)
    );
    let z = throughs(&events);
    let zones: Vec<&str> = z.iter().map(|t| t.zone.as_str()).collect();
    // The left sphere ends first (x -0.24), so it comes first, whatever the body's order; then
    // the pelvis, which still holds that point, from there to its own far side (x -0.27).
    assert_eq!(zones, ["leg_right", "leg_left", "pelvis"]);
    let thicknesses: Vec<f64> = z.iter().map(|t| t.thickness_m).collect();
    let [a, b, c] = &thicknesses[..3] else {
        panic!("{thicknesses:?}")
    };
    assert!(
        close(*a, 0.30, 1e-5) && close(*b, 0.18, 1e-5) && close(*c, 0.03, 1e-5),
        "{thicknesses:?}"
    );
    // Each hands the round on where it left it, with what it carried out.
    for pair in z.windows(2) {
        assert_eq!(pair[1].point, pair[0].exit, "{pair:?}");
        assert_eq!(pair[1].entry_j, pair[0].out_j, "{pair:?}");
    }
    let (e0, e3) = (z[0].entry_j, z[2].out_j);
    let taken: f64 = z.iter().map(|t| t.entry_j - t.out_j).sum();
    assert!(nearly(taken, e0 - e3), "{taken} against {}", e0 - e3);
    assert!(nearly(health(&sim, target), 100.0 - 0.05 * (e0 - e3)));
    assert_eq!(stop(&events).target, None);
}

#[test]
fn zones_that_do_not_overlap_give_the_events_and_the_numbers_they_always_did() {
    let mut w = range();
    // The same two spheres 6 cm apart: the right one from x 0.03 to 0.27, the left one from
    // x -0.27 to -0.03. Nothing holds the point where the round leaves one.
    let zones = vec![ball("leg_right", 0.4, 0.5), ball("leg_left", 0.4, -0.5)];
    let gun = side_gun(&mut w, m855(Some(0.6)), BALL_M);
    let target = add_body(&mut w, [0.0, 0.0, 0.0], zones);
    let (sim, events) = shoot(w, gun, SIDE);
    assert_eq!(names(&events), ["penetrate", "penetrate", "hit"]);
    let z = throughs(&events);
    let [first, second] = &z[..2] else {
        panic!("{z:?}")
    };
    assert_eq!(
        (first.zone.as_str(), second.zone.as_str()),
        ("leg_right", "leg_left")
    );
    // 24 cm of each. The second is met at its own surface, 6 cm on from where the round left
    // the first, with what it carried out of it.
    assert!(
        close(first.thickness_m, 0.24, 5e-5) && close(second.thickness_m, 0.24, 5e-5),
        "{first:?} {second:?}"
    );
    assert!(
        close(first.exit[0], 0.03, 1e-5) && close(second.point[0], -0.03, 1e-5),
        "{first:?} {second:?}"
    );
    assert_eq!(second.entry_j, first.out_j);
    assert_eq!(stop(&events).target, None);
    // Pinned on 2026-12-01, before the walk learnt to enter a zone it is inside already
    // (`docs/decisions.md`): the energies of the round going into the first zone, out of it and
    // out of the second, and the health left, each to a billionth.
    let h = health(&sim, target);
    assert!(nearly(first.entry_j, LEGS_APART_IN_J), "{}", first.entry_j);
    assert!(
        nearly(second.entry_j, LEGS_APART_MID_J),
        "{}",
        second.entry_j
    );
    assert!(nearly(second.out_j, LEGS_APART_OUT_J), "{}", second.out_j);
    assert!(nearly(h, LEGS_APART_HEALTH), "{h}");
}

/// The pins of `zones_that_do_not_overlap_give_the_events_and_the_numbers_they_always_did`.
const LEGS_APART_IN_J: f64 = 1670.1417751245538;
const LEGS_APART_MID_J: f64 = 1002.0925211693107;
const LEGS_APART_OUT_J: f64 = 334.0442665589012;
const LEGS_APART_HEALTH: f64 = 33.19512457171737;

#[test]
fn a_point_that_breaks_up_inside_an_arm_goes_on_into_the_abdomen_and_so_do_its_fragments() {
    let mut w = range();
    // It breaks 5 cm into the arm (x 0.220), 5.8 cm before the arm's far side: the fragments
    // go on as the round did (a cone a micrometre wide), through 5.8 cm of arm and 2.2 cm into
    // the abdomen, where their 8 cm runs out.
    let gun = side_gun(&mut w, m193(block(0.05, 1e-6)), ABDOMEN_M);
    let target = add_body(&mut w, [0.0, 0.0, 0.0], Vec::new());
    let (sim, events) = shoot(w, gun, SIDE);
    assert_eq!(
        names(&events),
        ["fragment", "penetrate", "hit"],
        "{:?}",
        names(&events)
    );
    let EventKind::Fragment {
        zone,
        point: broke,
        fragments,
        entry_speed_mps,
        speed_mps,
        zones,
        exit_j,
        ..
    } = one(&events, "fragment")
    else {
        panic!("{:?}", names(&events))
    };
    assert_eq!(zone, "arm_right");
    assert!(
        close(broke[0], 0.270 - 0.05, 2e-6) && close(broke[1], ABDOMEN_M, 0.01),
        "{broke:?}"
    );
    assert_eq!(fragments, 4);
    assert_eq!(
        zones,
        vec![vec!["arm_right".to_string(), "abdomen".to_string()]; 4],
        "every fragment goes on out of the arm into the abdomen"
    );
    let [arm] = &throughs(&events)[..] else {
        panic!("{events:?}")
    };
    assert_eq!(arm.zone, "arm_right");
    assert!(close(arm.thickness_m, 0.058, 2e-6), "{arm:?}");
    assert!(
        close(arm.exit[0], 0.162, 1e-6) && close(arm.point[0], broke[0], 1e-5),
        "{arm:?}"
    );
    let stop = stop(&events);
    assert_eq!(stop.target, Some(target));
    assert_eq!(
        stop.zone.as_deref(),
        Some("abdomen"),
        "the point stops in the abdomen"
    );
    assert_eq!(stop.point, arm.exit, "entered where it left the arm");
    // The 20 cm of depth it had left at the break, less the arm's 5.8 cm.
    assert!(
        stop.depth_m.is_some_and(|d| close(d, 0.142, 2e-6)),
        "{stop:?}"
    );
    assert_eq!(
        stop.energy_j, arm.out_j,
        "it had just that left and left it all there"
    );
    // Nothing left the body, and the energies are where the walk leaves them. Up to the break
    // the arm took a fifth of what the round came in with. Each fragment took the share of
    // its path of the depth it had left, per zone as a round does (2026-12-01; before, it
    // kept a fifth of its energy to itself): 5.8 cm of its 8 cm in the arm, then all the rest
    // in the abdomen, where its last 2.2 cm ran out, so nothing is carried out (`exit_j`).
    // The point took its 5.8 cm of the 20 cm it had left in the arm, then all the rest in
    // the abdomen, where it stopped.
    let m = 0.00356;
    let e_in = 0.5 * m * entry_speed_mps * entry_speed_mps;
    let e_break = 0.5 * m * speed_mps * speed_mps;
    let each = 0.1 * e_break;
    let f_arm = broke[0] - arm.exit[0];
    let frag_arm = each * f_arm / 0.08;
    let frag_belly = each - frag_arm;
    let in_arm = (e_in - e_break) + 4.0 * frag_arm + (arm.entry_j - arm.out_j);
    let in_belly = 4.0 * frag_belly + stop.energy_j;
    assert_eq!(
        exit_j,
        vec![0.0; 4],
        "every fragment's depth ran out in a zone"
    );
    assert!(
        within(in_arm + in_belly, e_in),
        "{} against {e_in}",
        in_arm + in_belly
    );
    let h = health(&sim, target);
    eprintln!("BREAK IN THE ARM: in {e_in} J, arm {in_arm} J, abdomen {in_belly} J, health {h}");
    assert!(
        nearly(h, 100.0 - 0.05 * (0.6 * in_arm + 0.9 * in_belly)),
        "{h}"
    );
    assert!(h > 45.0 && h < 52.0, "{h}");
    // The arm's share of the depth: a fifth before the break, the point's 29 % and four
    // fragments' 72 % each: it is disabled, and the other limbs are not touched.
    let limbs = sim.body(target).unwrap().limbs;
    assert_eq!(limbs.arm_right, 0.0);
    assert_eq!(
        (limbs.arm_left, limbs.leg_left, limbs.leg_right),
        (1.0, 1.0, 1.0)
    );
    assert!(sim.projectiles().is_empty());
}

#[test]
fn the_same_side_shot_twice_gives_the_same_events_and_hash() {
    let play = || {
        let mut w = range();
        let gun = side_gun(&mut w, m855(Some(0.6)), ABDOMEN_M);
        let target = add_body(&mut w, [0.0, 0.0, 0.0], Vec::new());
        let mut sim = Sim::new(w).unwrap();
        let mut hashes = Vec::new();
        sim.fire(gun, Some(SIDE), Some(0.0)).unwrap();
        let mut all = Vec::new();
        for _ in 0..660 {
            sim.step(1);
            all.extend(sim.take_events());
            hashes.push(sim.state_hash());
            if sim.projectiles().is_empty() && sim.tick() > 1 {
                break;
            }
        }
        (
            hashes,
            serde_json::to_string(&all).unwrap(),
            health(&sim, target),
            sim.body(target).unwrap().limbs,
        )
    };
    let (a, events_a, health_a, limbs_a) = play();
    let (b, events_b, health_b, limbs_b) = play();
    assert_eq!(a, b);
    assert_eq!(events_a, events_b);
    assert_eq!((health_a, limbs_a), (health_b, limbs_b));
    assert!(events_a.contains("\"abdomen\""), "{events_a}");
}
