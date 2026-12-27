//! A zone that is an opening in the wall of another (`docs/design/physics.md`, *Vehicle
//! damage*, *An opening in a wall*): a windscreen of 17 mm lies in the front wall of a cab of
//! 17 mm. A heavy round whose card goes through 17 mm and not through 34 pays the windscreen
//! once and the cab nothing, from outside in and from inside out; a light round stops in the
//! windscreen; a windscreen that is shot out is a hole; beside the windscreen the wall is
//! what it was, right up to its edge; a round that enters the windscreen aslant and leaves
//! it through its side has paid the windscreen once; a slanted round through a proud
//! windscreen that crosses the wall beside it pays the wall; a windscreen under a mount's
//! node turns with its wall; and over a sweep of seeded rounds what the walk meets is what
//! the geometry of the two boxes says by hand.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach its helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_math::{Portable, Rng, deg_to_rad, yaw_forward};
use gamecraft_sim::{Event, EventKind, Input, Sim, VehicleOutcome};
use gamecraft_world::{
    Body, Character, Component, EntityDraft, EntityId, Launcher, RingMount, Seat, Shape, ShapeKind,
    Vehicle, VehicleZone, Wheel,
};
use serde_json::json;

const GROUND: f64 = 0.0;
/// A generic heavy four-by-four, by public numbers of its class and no model in particular:
/// 5,500 kg, a wheelbase of 3.30 m, a track of 1.80 m, tyres of 37 in and 0.41 m of ground
/// clearance; its chassis 2.3 m wide, 1 m high and 4.8 m long, its base at the entity's
/// position.
const MASS_KG: f64 = 5500.0;
const WHEELBASE_M: f64 = 3.30;
const TRACK_M: f64 = 1.80;
const RADIUS_M: f64 = 0.47;
const REST_M: f64 = 0.35;
const CLEARANCE_M: f64 = 0.41;
const CAR: [f64; 3] = [2.3, 1.0, 4.8];
const START_Y: f64 = GROUND + CLEARANCE_M;
const MOUNT_Y: f64 = RADIUS_M - CLEARANCE_M + REST_M;
/// The armour of the brief's case: a windscreen of 17 mm in the wall of a cab of 17 mm.
const WALL_MM: f64 = 17.0;
/// A heavy round's card goes through 17 mm and not through 34; a light one's through neither.
const HEAVY_MM: f64 = 25.0;
const LIGHT_MM: f64 = 10.0;
const HEAVY_MPS: f64 = 800.0;
const LIGHT_MPS: f64 = 360.0;
/// A health a round of these tests never uses up.
const LASTING: f64 = 1.0e6;
/// The cab, in the entity's own frame: 2 m wide, 0.9 m high and 2 m long, so its front wall
/// is at z = -1.1 and its roof at y = 1.
const CAB_AT: [f64; 3] = [0.0, 0.55, -0.1];
const CAB_SIZE: [f64; 3] = [2.0, 0.9, 2.0];
const CAB_FRONT_Z: f64 = CAB_AT[2] - CAB_SIZE[2] / 2.0;
/// The windscreen: 1 m wide, 0.4 m high and 17 mm thick, its middle 0.7 m over the base: ten
/// centimetres under the roof and forty over the floor, so only the front wall can be its
/// wall.
const PANE_SIZE: [f64; 3] = [1.0, 0.4, 0.017];
const PANE_Y: f64 = 0.7;
/// How far a gun stands from the wall it shoots at, along its aim.
const RANGE_M: f64 = 10.0;
/// Where the truck stands on the flat: facing north (-z).
const CAR_AT: [f64; 3] = [0.0, START_Y, 0.0];
/// The ring's axis through the trunnion, over the roof, and the muzzle of its weapon.
const TRUNNION: [f64; 3] = [0.0, 1.1, 0.2];
const MUZZLE: [f64; 3] = [0.0, 1.2, -0.8];
/// The turret on the ring: a box centred on the ring's axis, 1.2 m wide, 1 m high and 1.2 m
/// long, its front wall at z = -0.4; its windscreen 0.8 m wide and 0.3 m high, over the
/// gunner's head.
const TURRET_AT: [f64; 3] = [0.0, 1.45, 0.2];
const TURRET_SIZE: [f64; 3] = [1.2, 1.0, 1.2];
const TURRET_FRONT_Z: f64 = TURRET_AT[2] - TURRET_SIZE[2] / 2.0;
const TURRET_PANE_SIZE: [f64; 3] = [0.8, 0.3, 0.017];
const TURRET_PANE_Y: f64 = 1.75;
/// The gunner's seat, on the ring's axis.
const GUNNER_SEAT: [f64; 3] = [0.0, 0.1, 0.2];
const GUNNER_EXIT: [f64; 3] = [1.6, 0.0, 0.2];
/// A slant of the tests, degrees from the wall's normal towards the truck's right.
const SLANT_DEG: f64 = 20.0;
/// The yaw of a round that travels south, into the cab's front wall.
const SOUTH: f64 = 180.0;

fn wheels() -> Vec<Wheel> {
    let at = |x: f64, z: f64| Wheel {
        radius_m: RADIUS_M,
        suspension_m: REST_M,
        ..Wheel::at([x, MOUNT_Y, z])
    };
    vec![
        Wheel {
            steer: true,
            ..at(-TRACK_M / 2.0, -WHEELBASE_M / 2.0)
        },
        Wheel {
            steer: true,
            ..at(TRACK_M / 2.0, -WHEELBASE_M / 2.0)
        },
        Wheel {
            drive: true,
            ..at(-TRACK_M / 2.0, WHEELBASE_M / 2.0)
        },
        Wheel {
            drive: true,
            ..at(TRACK_M / 2.0, WHEELBASE_M / 2.0)
        },
    ]
}

/// A zone from its JSON, as the document reads it.
fn zone(value: serde_json::Value) -> VehicleZone {
    serde_json::from_value(value).unwrap()
}

/// A crew box of 17 mm all round called `cab`, under `on`'s node where `on` says one.
fn crew_box(at: [f64; 3], size: [f64; 3], health: f64, on: Option<&str>) -> VehicleZone {
    let mut value = json!({
        "name": "cab",
        "box": {"at": at, "size": size},
        "part": "crew",
        "armour_mm": WALL_MM,
        "health": health
    });
    if let Some(on) = on {
        value["on"] = json!(on);
    }
    zone(value)
}

/// A pane of 17 mm of glass called `windscreen` in the front wall of `cab`, `sunk` metres
/// into it (0: flush with the wall; below 0: proud of it), under `on`'s node where `on` says
/// one. It opens the cab.
fn pane_in(
    at: [f64; 3],
    size: [f64; 3],
    wall_z: f64,
    sunk_m: f64,
    health: f64,
    on: Option<&str>,
) -> VehicleZone {
    let mut value = json!({
        "name": "windscreen",
        "box": {"at": [at[0], at[1], wall_z + sunk_m + size[2] / 2.0], "size": size},
        "armour_mm": WALL_MM,
        "health": health,
        "opens": "cab"
    });
    if let Some(on) = on {
        value["on"] = json!(on);
    }
    zone(value)
}

/// The cab of the hull.
fn cab(health: f64) -> VehicleZone {
    crew_box(CAB_AT, CAB_SIZE, health, None)
}

/// The windscreen of the hull's cab.
fn windscreen(sunk_m: f64, health: f64) -> VehicleZone {
    pane_in(
        [0.0, PANE_Y, 0.0],
        PANE_SIZE,
        CAB_FRONT_Z,
        sunk_m,
        health,
        None,
    )
}

/// The cab and its windscreen, both with a health a round never uses up.
fn zones(sunk_m: f64) -> Vec<VehicleZone> {
    vec![cab(LASTING), windscreen(sunk_m, LASTING)]
}

/// The ring mount of the gunner's seat, its nodes `ring` and `cradle`; the ring goes round.
fn mount() -> RingMount {
    RingMount {
        ring: "ring".into(),
        cradle: "cradle".into(),
        trunnion: TRUNNION,
        muzzle: MUZZLE,
        ring_axis: None,
        launcher: Launcher {
            muzzle_velocity_mps: HEAVY_MPS,
            magazine: 100,
            ..Launcher::default()
        },
        traverse: None,
        elevation: [-10.0, 60.0],
        traverse_deg_s: 30.0,
        elevation_deg_s: 20.0,
    }
}

/// The truck with `zones`, at `position`, with a gunner's seat on a ring mount where `mounted`.
fn truck(
    world: &mut gamecraft_world::World,
    position: [f64; 3],
    zones: Vec<VehicleZone>,
    mounted: bool,
) -> EntityId {
    let mut component = Vehicle {
        wheels: wheels(),
        zones,
        engine_force_n: 16_000.0,
        drag: 8.0,
        ..Vehicle::default()
    };
    if mounted {
        component.seats = vec![Seat {
            mount: Some(mount()),
            ..Seat::at("gunner", GUNNER_SEAT, GUNNER_EXIT)
        }];
    }
    world
        .add_entity(EntityDraft {
            name: "Truck".into(),
            position,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: CAR,
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(MASS_KG)),
                Component::Vehicle(component),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A heavy machine gun's ball round: 40 g at 800 m/s, no spread, its card `HEAVY_MM` of armour
/// at 800 m/s; it hurts a zone with a tenth of a joule per joule.
fn heavy(height: f64) -> Launcher {
    Launcher {
        muzzle_velocity_mps: HEAVY_MPS,
        mass_kg: 0.040,
        ballistic_coefficient: 500.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 30,
        reload_s: 3.0,
        damage_per_joule: 0.1,
        muzzle_height_m: height,
        max_flight_s: 10.0,
        sound_range_m: 0.0,
        diameter_mm: Some(12.7),
        penetrator: 1.9,
        penetration_mm: Some(HEAVY_MM),
        penetration_ref_mps: Some(HEAVY_MPS),
        ..Launcher::default()
    }
}

/// A pistol-class round: 8 g at 360 m/s, no spread, its card `LIGHT_MM` of armour at 360 m/s.
fn light(height: f64) -> Launcher {
    Launcher {
        muzzle_velocity_mps: LIGHT_MPS,
        mass_kg: 0.008,
        ballistic_coefficient: 70.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 17,
        reload_s: 2.0,
        damage_per_joule: 1.0,
        muzzle_height_m: height,
        max_flight_s: 10.0,
        sound_range_m: 0.0,
        diameter_mm: Some(9.0),
        penetrator: 1.0,
        penetration_mm: Some(LIGHT_MM),
        penetration_ref_mps: Some(LIGHT_MPS),
        ..Launcher::default()
    }
}

fn add_gun(
    world: &mut gamecraft_world::World,
    name: &str,
    at: [f64; 3],
    launcher: Launcher,
) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components: vec![Component::Launcher(launcher)],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// Someone at `position` without hit zones: a body a round stops in.
fn add_body(world: &mut gamecraft_world::World, name: &str, position: [f64; 3]) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position,
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The direction of a look, as `Sim::fire` reads `yaw_deg` and `pitch_deg`.
fn aim_direction(yaw_deg: f64, pitch_deg: f64) -> [f64; 3] {
    let f = yaw_forward(yaw_deg);
    let (sin_p, cos_p) = deg_to_rad(pitch_deg).psin_cos();
    [f.x * cos_p, sin_p, f.z * cos_p]
}

/// Where the point `local` of the truck's own frame is in the world, the truck standing at
/// `base` unturned.
fn over(base: [f64; 3], local: [f64; 3]) -> [f64; 3] {
    [base[0] + local[0], base[1] + local[1], base[2] + local[2]]
}

/// A gun whose round, fired along `yaw_deg` and `pitch_deg`, crosses the plane z = `wall_z`
/// of the truck's own frame at (`target[0]`, `target[1]`) over the truck's base: it stands
/// `range` back along its aim. The gun stands on the ground, and its muzzle height is over
/// its own position.
fn gun_at(
    world: &mut gamecraft_world::World,
    name: &str,
    base: [f64; 3],
    launcher: Launcher,
    target: [f64; 2],
    wall_z: f64,
    aim: (f64, f64),
) -> EntityId {
    let (yaw_deg, pitch_deg) = aim;
    let d = aim_direction(yaw_deg, pitch_deg);
    let mut launcher = launcher;
    launcher.muzzle_height_m = base[1] + target[1] - GROUND - d[1] * RANGE_M;
    let at = [
        base[0] + target[0] - d[0] * RANGE_M,
        GROUND,
        base[2] + wall_z - d[2] * RANGE_M,
    ];
    add_gun(world, name, at, launcher)
}

/// A gun `RANGE_M` ahead of the cab's front wall, firing south, level, its round crossing the
/// wall at `x` and `y` over the truck's base.
fn front_gun(
    world: &mut gamecraft_world::World,
    name: &str,
    base: [f64; 3],
    launcher: Launcher,
    x: f64,
    y: f64,
) -> EntityId {
    gun_at(
        world,
        name,
        base,
        launcher,
        [x, y],
        CAB_FRONT_Z,
        (SOUTH, 0.0),
    )
}

/// A gun at `local` of the truck's own frame (its height over the truck's base), firing
/// along `yaw_deg`, level.
fn inside_gun(
    world: &mut gamecraft_world::World,
    name: &str,
    base: [f64; 3],
    launcher: Launcher,
    local: [f64; 3],
) -> EntityId {
    let mut launcher = launcher;
    launcher.muzzle_height_m = base[1] + local[1] - GROUND;
    add_gun(
        world,
        name,
        over(base, [local[0], GROUND - base[1], local[2]]),
        launcher,
    )
}

/// The truck with `zones` (and a gunner's seat on a ring mount where `mounted`), settled once
/// to read where its base stands; `guns` adds what shoots at it, over that base; the
/// simulation settled again, and the truck.
fn scene(
    zones: Vec<VehicleZone>,
    mounted: bool,
    guns: impl FnOnce(&mut gamecraft_world::World, [f64; 3]),
) -> (Sim, EntityId) {
    let mut world = common::flat_world(GROUND);
    let car = truck(&mut world, CAR_AT, zones, mounted);
    let mut settled = Sim::new(world).unwrap();
    settled.step(30);
    let base = settled.world().entity(car).unwrap().position;
    let mut world = settled.into_world();
    guns(&mut world, base);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.take_events();
    (sim, car)
}

/// Fires one round from `gun` along `yaw_deg` and `pitch_deg` and steps until its flight is
/// over: every event of the ticks it flew, in order.
fn shoot(sim: &mut Sim, gun: EntityId, yaw_deg: f64, pitch_deg: f64) -> Vec<Event> {
    // A gun that fired a moment ago is ready again: its rate is 0.1 s, six ticks.
    sim.step(8);
    sim.take_events();
    sim.fire(gun, Some(yaw_deg), Some(pitch_deg)).unwrap();
    let mut all = Vec::new();
    for _ in 0..660 {
        sim.step(1);
        all.extend(sim.take_events());
        if sim.projectiles().is_empty() && sim.tick() > 1 {
            break;
        }
    }
    all
}

fn of_kind<'e>(events: &'e [Event], name: &str) -> Vec<&'e Event> {
    events.iter().filter(|e| e.kind.name() == name).collect()
}

fn names(events: &[Event]) -> Vec<&'static str> {
    events.iter().map(|e| e.kind.name()).collect()
}

/// The entity called `name`.
fn named(sim: &Sim, name: &str) -> EntityId {
    sim.world()
        .entities()
        .find(|e| e.name == name)
        .map(|e| e.id)
        .unwrap_or_else(|| panic!("no entity {name}"))
}

/// A `vehicle_hit`: its zone, what came of it, and the health it took off (a hole takes
/// nothing, a wall paid takes something).
#[derive(Debug, Clone, PartialEq)]
struct Met {
    zone: &'static str,
    outcome: VehicleOutcome,
    paid: bool,
}

fn met(kind: &EventKind) -> Option<Met> {
    let EventKind::VehicleHit {
        zone,
        outcome,
        damage,
        ..
    } = kind
    else {
        return None;
    };
    Some(Met {
        zone: match zone.as_str() {
            "cab" => "cab",
            "windscreen" => "windscreen",
            _ => "other",
        },
        outcome: *outcome,
        paid: *damage > 0.0,
    })
}

/// Every `vehicle_hit` of `events`, in order.
fn mets(events: &[Event]) -> Vec<Met> {
    events.iter().filter_map(|e| met(&e.kind)).collect()
}

/// A wall paid and gone through.
fn paid(zone: &'static str) -> Met {
    Met {
        zone,
        outcome: VehicleOutcome::Through,
        paid: true,
    }
}

/// A zone crossed through a hole, or a pane shot out: nothing paid.
fn hole(zone: &'static str) -> Met {
    Met {
        zone,
        outcome: VehicleOutcome::Through,
        paid: false,
    }
}

/// A wall the round stopped in.
fn stopped(zone: &'static str) -> Met {
    Met {
        zone,
        outcome: VehicleOutcome::Stops,
        paid: false,
    }
}

/// The `hit` at the end of the round: whom (the truck, somebody else, nothing), in what zone,
/// where and how fast.
#[derive(Debug)]
struct Stop {
    target: Option<EntityId>,
    zone: Option<String>,
    point: [f64; 3],
    speed_mps: f64,
}

fn stop(events: &[Event]) -> Option<Stop> {
    let EventKind::Hit {
        target,
        zone,
        point,
        speed_mps,
        ..
    } = &of_kind(events, "hit").last()?.kind
    else {
        panic!("{:?}", names(events))
    };
    Some(Stop {
        target: *target,
        zone: zone.clone(),
        point: *point,
        speed_mps: *speed_mps,
    })
}

/// The health the round took off the zone `zone`, from the `vehicle_hit` that paid it.
fn damage(events: &[Event], zone: &str) -> f64 {
    of_kind(events, "vehicle_hit")
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::VehicleHit {
                zone: hit, damage, ..
            } if hit == zone => Some(*damage),
            _ => None,
        })
        .sum()
}

/// The health of the zone `zone` of the truck, as the simulation keeps it.
fn health(sim: &Sim, car: EntityId, zone: &str) -> f64 {
    sim.vehicle_zones(car)
        .unwrap()
        .into_iter()
        .find(|read| read.name == zone)
        .unwrap_or_else(|| panic!("no zone {zone}"))
        .health
}

fn close(a: f64, b: f64, within: f64) -> bool {
    (a - b).abs() <= within
}

/// A body standing 4.1 m behind the cab's front wall on the round's way: what a round has
/// left when it comes out of the cab is read on it.
fn target_behind(world: &mut gamecraft_world::World, base: [f64; 3]) {
    add_body(
        world,
        "Target",
        over(base, [0.0, GROUND - base[1], CAB_FRONT_Z + 4.1]),
    );
}

/// The heavy round's card where it meets the wall, 10 m on: 25 mm less a hair.
fn heavy_card_mm() -> f64 {
    HEAVY_MM * ((HEAVY_MPS - 0.1) / HEAVY_MPS).ppowi(2)
}

/// The heavy round's speed after `armour_mm` of armour: the share its card keeps.
fn heavy_speed_after(armour_mm: f64) -> f64 {
    let keep = (heavy_card_mm() - armour_mm) / heavy_card_mm();
    (HEAVY_MPS - 0.1) * keep.sqrt()
}

/// The heavy round's damage through `armour_mm` of a hollow zone, a tenth of a joule to the
/// health: 12.8 kJ going in, less what the armour kept.
fn heavy_damage_through(armour_mm: f64) -> f64 {
    let keep = (heavy_card_mm() - armour_mm) / heavy_card_mm();
    0.5 * 0.040 * (HEAVY_MPS - 0.1).ppowi(2) * (1.0 - keep) * 0.1
}

#[test]
fn a_heavy_round_goes_through_the_windscreen_into_the_cab_and_pays_one_wall() {
    let play = || {
        let (mut sim, car) = scene(
            vec![cab(400.0), windscreen(0.0, 100.0)],
            false,
            |w, base| {
                front_gun(w, "heavy", base, heavy(0.0), 0.0, PANE_Y);
                target_behind(w, base);
            },
        );
        let gun = named(&sim, "heavy");
        let target = named(&sim, "Target");
        let events = shoot(&mut sim, gun, SOUTH, 0.0);
        (sim, car, target, events)
    };
    let (sim, car, target, events) = play();
    let got = mets(&events);
    // The windscreen first, and then the zone it is in: the glass is paid and the cab is
    // crossed for nothing. Before, the round paid the cab's 17 mm too once it left the glass
    // through the face the two share: 34 mm, and it stopped where it should be inside.
    assert_eq!(
        got,
        vec![paid("windscreen"), hole("cab")],
        "{:?}",
        names(&events)
    );
    // What it left in the glass: all it had going in less the share the glass left it. That
    // is more than the glass's 100: it is shot out, said once.
    let taken = damage(&events, "windscreen");
    assert!(
        close(taken, heavy_damage_through(WALL_MM), 3.0),
        "{taken} against {}",
        heavy_damage_through(WALL_MM)
    );
    let disabled: Vec<&Event> = of_kind(&events, "vehicle_disabled");
    assert_eq!(disabled.len(), 1, "{:?}", names(&events));
    assert!(matches!(
        &disabled[0].kind,
        EventKind::VehicleDisabled { zone, .. } if zone == "windscreen"
    ));
    // On through the cab and out of its back: the body behind takes what the glass left,
    // 800 x sqrt(0.32), about 450 m/s.
    let end = stop(&events).expect("the round ends in the body behind");
    assert_eq!(end.target, Some(target), "{end:?}");
    assert!(
        close(end.speed_mps, heavy_speed_after(WALL_MM), 8.0),
        "{} against {}",
        end.speed_mps,
        heavy_speed_after(WALL_MM)
    );
    assert!(
        close(end.point[2], CAR_AT[2] + CAB_FRONT_Z + 4.1, 0.3),
        "{end:?}"
    );
    assert_eq!(health(&sim, car, "windscreen"), 0.0);
    assert_eq!(health(&sim, car, "cab"), 400.0, "the cab paid nothing");
    assert_eq!(damage(&events, "cab"), 0.0);
    // The same shot from a fresh world: the same events, the same hash, the same zones.
    let (again, car_again, _, events_again) = play();
    assert_eq!(mets(&events_again), got);
    assert_eq!(sim.state_hash(), again.state_hash());
    assert_eq!(sim.vehicle_zones(car), again.vehicle_zones(car_again));
}

#[test]
fn a_light_round_stops_in_the_windscreen_and_the_cab_stays_whole() {
    let (mut sim, car) = scene(
        vec![cab(400.0), windscreen(0.0, 100.0)],
        false,
        |w, base| {
            front_gun(w, "light", base, light(0.0), 0.0, PANE_Y);
            target_behind(w, base);
        },
    );
    let gun = named(&sim, "light");
    let events = shoot(&mut sim, gun, SOUTH, 0.0);
    assert_eq!(
        mets(&events),
        vec![stopped("windscreen")],
        "{:?}",
        names(&events)
    );
    let end = stop(&events).unwrap();
    assert_eq!(
        (end.target, end.zone.as_deref()),
        (Some(car), Some("windscreen"))
    );
    assert_eq!(
        health(&sim, car, "windscreen"),
        100.0,
        "a stopped round takes nothing"
    );
    assert_eq!(health(&sim, car, "cab"), 400.0);
}

#[test]
fn from_inside_out_the_round_pays_the_windscreen_once_and_the_cab_nothing() {
    // A gun in the cab, half a metre behind the glass, firing north through it.
    let inside = |w: &mut gamecraft_world::World, base: [f64; 3]| {
        inside_gun(w, "inside", base, heavy(0.0), [0.0, PANE_Y, 0.5]);
    };
    let (mut sim, car) = scene(vec![cab(400.0), windscreen(0.0, 100.0)], false, inside);
    let gun = named(&sim, "inside");
    let events = shoot(&mut sim, gun, 0.0, 0.0);
    let got = mets(&events);
    assert_eq!(got, vec![paid("windscreen")], "{:?}", names(&events));
    let taken = damage(&events, "windscreen");
    assert!(close(taken, heavy_damage_through(WALL_MM), 4.0), "{taken}");
    // Out through the glass and away: the way out of the cab is no meeting, and the round's
    // flight ends off the truck.
    if let Some(end) = stop(&events) {
        assert_ne!(end.target, Some(car), "{end:?}");
        assert!(end.point[2] < CAR_AT[2] + CAB_FRONT_Z, "{end:?}");
    }
    assert_eq!(
        health(&sim, car, "cab"),
        400.0,
        "the cab is not paid on the way out"
    );

    // A light round from inside stops in the glass.
    let (mut sim, car) = scene(
        vec![cab(400.0), windscreen(0.0, 100.0)],
        false,
        |w, base| {
            inside_gun(w, "inside", base, light(0.0), [0.0, PANE_Y, 0.5]);
        },
    );
    let gun = named(&sim, "inside");
    let events = shoot(&mut sim, gun, 0.0, 0.0);
    assert_eq!(
        mets(&events),
        vec![stopped("windscreen")],
        "{:?}",
        names(&events)
    );
    let end = stop(&events).unwrap();
    assert_eq!(
        (end.target, end.zone.as_deref()),
        (Some(car), Some("windscreen"))
    );
    assert_eq!(health(&sim, car, "cab"), 400.0);
}

#[test]
fn a_windscreen_shot_out_is_a_hole_and_a_round_through_it_pays_nothing() {
    let (mut sim, car) = scene(
        vec![cab(400.0), windscreen(0.0, 100.0)],
        false,
        |w, base| {
            front_gun(w, "heavy", base, heavy(0.0), 0.0, PANE_Y);
            front_gun(w, "light", base, light(0.0), 0.0, PANE_Y);
            target_behind(w, base);
        },
    );
    let heavy_gun = named(&sim, "heavy");
    let light_gun = named(&sim, "light");
    let target = named(&sim, "Target");
    // The first heavy round shoots the glass out.
    let events = shoot(&mut sim, heavy_gun, SOUTH, 0.0);
    assert_eq!(mets(&events), vec![paid("windscreen"), hole("cab")]);
    assert_eq!(health(&sim, car, "windscreen"), 0.0);
    let first = stop(&events).unwrap();
    assert_eq!(first.target, Some(target));
    let slowed = first.speed_mps;
    assert!(close(slowed, heavy_speed_after(WALL_MM), 8.0), "{first:?}");
    // The second goes through the hole at its own speed: nothing of the glass, nothing of the
    // cab, and the body behind takes all it has.
    let events = shoot(&mut sim, heavy_gun, SOUTH, 0.0);
    assert_eq!(
        mets(&events),
        vec![hole("windscreen"), hole("cab")],
        "{:?}",
        names(&events)
    );
    assert_eq!(damage(&events, "windscreen") + damage(&events, "cab"), 0.0);
    let second = stop(&events).unwrap();
    assert_eq!(second.target, Some(target), "{second:?}");
    assert!(
        second.speed_mps > 790.0 && second.speed_mps > slowed + 300.0,
        "{} then {}",
        slowed,
        second.speed_mps
    );
    // A light round, that stops in glass, goes through the hole too.
    let events = shoot(&mut sim, light_gun, SOUTH, 0.0);
    assert_eq!(mets(&events), vec![hole("windscreen"), hole("cab")]);
    let third = stop(&events).unwrap();
    assert_eq!(third.target, Some(target), "{third:?}");
    assert!(third.speed_mps > 330.0, "{third:?}");
    // No word of the glass being shot out again, and the cab's health is what it was.
    assert_eq!(of_kind(&events, "vehicle_disabled").len(), 0);
    assert_eq!(health(&sim, car, "cab"), 400.0);
    // Mended, the glass stops the light round again.
    assert_eq!(
        sim.repair_vehicle(car, Some(1)).unwrap(),
        vec!["windscreen"]
    );
    let events = shoot(&mut sim, light_gun, SOUTH, 0.0);
    assert_eq!(
        mets(&events),
        vec![stopped("windscreen")],
        "{:?}",
        names(&events)
    );
}

#[test]
fn beside_the_windscreen_the_cab_is_what_it_was_right_up_to_its_edge() {
    let (mut sim, car) = scene(
        vec![cab(LASTING), windscreen(0.0, LASTING)],
        false,
        |w, base| {
            front_gun(w, "beside", base, heavy(0.0), 0.6, PANE_Y);
            front_gun(w, "edge_out", base, heavy(0.0), 0.502, PANE_Y);
            front_gun(w, "edge_in", base, heavy(0.0), 0.498, PANE_Y);
            front_gun(w, "light", base, light(0.0), 0.6, PANE_Y);
            target_behind(w, base);
        },
    );
    // Ten centimetres beside the glass: the cab's wall is paid as if there were none.
    let beside = named(&sim, "beside");
    let events = shoot(&mut sim, beside, SOUTH, 0.0);
    assert_eq!(mets(&events), vec![paid("cab")], "{:?}", names(&events));
    let taken = damage(&events, "cab");
    assert!(
        close(taken, heavy_damage_through(WALL_MM), 3.0),
        "what one wall costs: {taken}"
    );
    // It came in 0.6 m beside the middle and was turned by the armour: it passes the body
    // behind, which stands on the middle, and does not end in the truck.
    if let Some(end) = stop(&events) {
        assert_ne!(end.target, Some(car), "{end:?}");
    }
    assert_eq!(health(&sim, car, "cab"), LASTING - taken);
    assert_eq!(
        health(&sim, car, "windscreen"),
        LASTING,
        "the glass beside is not touched"
    );
    // A light round stops in the wall there.
    let light = named(&sim, "light");
    let events = shoot(&mut sim, light, SOUTH, 0.0);
    assert_eq!(mets(&events), vec![stopped("cab")], "{:?}", names(&events));
    let end = stop(&events).unwrap();
    assert_eq!((end.target, end.zone.as_deref()), (Some(car), Some("cab")));
    assert_eq!(
        health(&sim, car, "cab"),
        LASTING - taken,
        "a stopped round takes nothing"
    );
    // Two millimetres beyond the glass's edge the wall is still paid; two millimetres within
    // it the round is in the hole, and pays the glass alone.
    let edgeout = named(&sim, "edge_out");
    let events = shoot(&mut sim, edgeout, SOUTH, 0.0);
    assert_eq!(mets(&events), vec![paid("cab")], "{:?}", names(&events));
    let cab_health = health(&sim, car, "cab");
    let edgein = named(&sim, "edge_in");
    let events = shoot(&mut sim, edgein, SOUTH, 0.0);
    assert_eq!(
        mets(&events),
        vec![paid("windscreen"), hole("cab")],
        "{:?}",
        names(&events)
    );
    assert_eq!(health(&sim, car, "cab"), cab_health, "the cab paid nothing");
}

#[test]
fn a_round_that_enters_the_windscreen_aslant_and_leaves_it_through_its_side_pays_it_once() {
    // The glass is sunk 3 cm into the wall. A round 20 degrees aslant crosses the wall 11 mm
    // from the glass's right edge and its front face 3 mm from it, and leaves the glass
    // through that side before it reaches the back face: it has paid the glass along its
    // 18 mm of path, and it is in the cab. The wall it crossed lay in the opening, and the
    // frame about the glass is no face of the cab's: nothing more is paid.
    let (sin_s, cos_s) = deg_to_rad(SLANT_DEG).psin_cos();
    let sunk = 0.03;
    let pane_x = 0.5 - 0.003;
    let wall_x = pane_x - sunk * sin_s / cos_s;
    let yaw = SOUTH + SLANT_DEG;
    let (mut sim, car) = scene(zones(sunk), false, |w, base| {
        gun_at(
            w,
            "aslant",
            base,
            heavy(0.0),
            [wall_x, PANE_Y],
            CAB_FRONT_Z,
            (yaw, 0.0),
        );
    });
    let aslant = named(&sim, "aslant");
    let events = shoot(&mut sim, aslant, yaw, 0.0);
    assert_eq!(
        mets(&events),
        vec![hole("cab"), paid("windscreen")],
        "{:?}",
        names(&events)
    );
    assert_eq!(
        health(&sim, car, "cab"),
        LASTING,
        "the wall in the opening is not paid"
    );
    // Along 17 mm of glass at 20 degrees, 18 mm: more than square on, where it would be 870.
    let taken = damage(&events, "windscreen");
    assert!(taken > heavy_damage_through(WALL_MM) + 30.0, "{taken}");
    assert_eq!(health(&sim, car, "windscreen"), LASTING - taken);
    // On through the cab and out; the round does not end in the truck.
    if let Some(end) = stop(&events) {
        assert_ne!(end.target, Some(car), "{end:?}");
    }
}

#[test]
fn a_slanted_round_through_a_proud_windscreen_that_crosses_the_wall_beside_it_pays_the_wall() {
    // The glass stands 1 cm proud of the wall. A round 20 degrees aslant leaves it through
    // its side before it comes to the wall's plane, and crosses that plane 1.6 mm beside the
    // glass: the wall is whole there, and is met as a wall: the round ends in it, for after
    // 18 mm of glass it has a card of 7 mm left. The same slant 8 mm further in crosses the
    // plane within the glass: the wall is not paid and the round goes on into the cab.
    let (sin_s, cos_s) = deg_to_rad(SLANT_DEG).psin_cos();
    let proud = -0.01;
    let pane_front_z = CAB_FRONT_Z + proud;
    let yaw = SOUTH + SLANT_DEG;
    let wall_x = |pane_x: f64| pane_x + 0.01 * sin_s / cos_s;
    assert!(
        wall_x(0.498) > 0.5 && wall_x(0.498) < 0.51,
        "{}",
        wall_x(0.498)
    );
    assert!(
        wall_x(0.49) < 0.5 && wall_x(0.49) > 0.49,
        "{}",
        wall_x(0.49)
    );
    let (mut sim, car) = scene(zones(proud), false, |w, base| {
        gun_at(
            w,
            "outside",
            base,
            heavy(0.0),
            [0.498, PANE_Y],
            pane_front_z,
            (yaw, 0.0),
        );
        gun_at(
            w,
            "within",
            base,
            heavy(0.0),
            [0.49, PANE_Y],
            pane_front_z,
            (yaw, 0.0),
        );
    });
    let outside = named(&sim, "outside");
    let events = shoot(&mut sim, outside, yaw, 0.0);
    assert_eq!(
        mets(&events),
        vec![paid("windscreen"), stopped("cab")],
        "{:?}",
        names(&events)
    );
    assert_eq!(damage(&events, "cab"), 0.0, "a stopped round takes nothing");
    let end = stop(&events).expect("it ends in the cab's wall");
    assert_eq!((end.target, end.zone.as_deref()), (Some(car), Some("cab")));
    assert_eq!(health(&sim, car, "cab"), LASTING);
    let cab_health = health(&sim, car, "cab");
    let within = named(&sim, "within");
    let events = shoot(&mut sim, within, yaw, 0.0);
    assert_eq!(
        mets(&events),
        vec![paid("windscreen"), hole("cab")],
        "{:?}",
        names(&events)
    );
    assert_eq!(
        health(&sim, car, "cab"),
        cab_health,
        "crossed in the opening"
    );
    if let Some(end) = stop(&events) {
        assert_ne!(end.target, Some(car), "{end:?}");
    }
}

/// How far into the cab's front face a round that passes the sunk pane aslant crosses it:
/// 8 mm within the footprint of the glass (x = 0.5), so that it passes the glass itself,
/// 3 cm further in, `PASS_AT_GLASS` beside its edge, without touching it.
const PASS_X_AT_WALL: f64 = 0.492;

/// Where the round that passes the sunk pane aslant (20 degrees) is when it comes to the
/// depth of the glass's back: beside the glass's edge, never in it.
fn pass_x_at_glass(sunk: f64) -> f64 {
    PASS_X_AT_WALL + sunk * deg_to_rad(SLANT_DEG).ptan()
}

#[test]
fn a_sunk_windscreen_passed_aslant_is_the_wall_paid_once() {
    // A round 20 degrees aslant crosses the cab's front face 8 mm within the footprint of
    // the glass, which is sunk 3 cm into the wall, and passes it 3 mm beside its edge: it
    // never touches the glass. The wall is whole on its line, and is paid once, as any wall
    // is; the glass is not touched. Before, the footprint alone made the wall a hole: free
    // armour for every slanted round, a slit round every windscreen.
    let sunk = 0.03;
    let at_glass = pass_x_at_glass(sunk);
    assert!(
        at_glass > 0.5 && at_glass < 0.505,
        "beside the glass, not in it: {at_glass}"
    );
    let yaw = SOUTH + SLANT_DEG;
    let (mut sim, car) = scene(zones(sunk), false, |w, base| {
        gun_at(
            w,
            "slip",
            base,
            heavy(0.0),
            [PASS_X_AT_WALL, PANE_Y],
            CAB_FRONT_Z,
            (yaw, 0.0),
        );
    });
    let slip = named(&sim, "slip");
    let events = shoot(&mut sim, slip, yaw, 0.0);
    assert_eq!(
        mets(&events),
        vec![paid("cab")],
        "the wall is paid once: {:?}",
        names(&events)
    );
    // Along a path 20 degrees from the wall's normal the wall is thicker, 17 / cos 20 mm,
    // and what it costs is what that path costs.
    let along = WALL_MM / deg_to_rad(SLANT_DEG).pcos();
    assert!(
        close(damage(&events, "cab"), heavy_damage_through(along), 3.0),
        "what one slanted wall costs: {}",
        damage(&events, "cab")
    );
    assert_eq!(
        health(&sim, car, "windscreen"),
        LASTING,
        "the glass is not touched"
    );
    assert_eq!(health(&sim, car, "cab"), LASTING - damage(&events, "cab"));
    // On through the cab and out of its back, slanting: the round does not end in the truck.
    if let Some(end) = stop(&events) {
        assert_ne!(end.target, Some(car), "{end:?}");
    }
}

#[test]
fn from_inside_out_a_sunk_windscreen_passed_aslant_is_the_cabin_s_way_out() {
    // The same line backwards, from a muzzle inside the cab: the round passes the sunk glass
    // beside its edge and leaves the cab through its front wall. The glass is not touched.
    // The way out of a hollow zone is no meeting, as it is for the cabin through any of its
    // walls (physics.md, *Vehicle damage*, 2026-12-08): a round that starts inside pays
    // nothing to get out, through a wall of steel as through an opening it misses. What a
    // round pays on its way in is the rule of the opening; its way out is the cabin's own.
    let sunk = 0.03;
    let yaw = SLANT_DEG;
    // A muzzle 0.45 m behind the front face, on the line through (PASS_X_AT_WALL, PANE_Y)
    // of the face: it is beside the glass's edge all along, and still inside the cab.
    let muzzle_x = PASS_X_AT_WALL + (sunk + PANE_SIZE[2] + 0.4) * deg_to_rad(SLANT_DEG).ptan();
    assert!(
        muzzle_x > pass_x_at_glass(sunk) && muzzle_x < 0.7,
        "{muzzle_x}"
    );
    let (mut sim, car) = scene(zones(sunk), false, |w, base| {
        inside_gun(
            w,
            "inside",
            base,
            heavy(0.0),
            [muzzle_x, PANE_Y, CAB_FRONT_Z + sunk + PANE_SIZE[2] + 0.4],
        );
    });
    let inside = named(&sim, "inside");
    let events = shoot(&mut sim, inside, yaw, 0.0);
    assert_eq!(mets(&events), vec![], "{:?}", names(&events));
    assert_eq!(health(&sim, car, "windscreen"), LASTING);
    assert_eq!(health(&sim, car, "cab"), LASTING);
    if let Some(end) = stop(&events) {
        assert_ne!(end.target, Some(car), "{end:?}");
    }
}

/// The cab with a windscreen that reaches to its very sides: as wide as the cab, sunk 3 cm
/// into its front wall, flush with the front of the roof and the floor's line at y = 0.7.
fn edge_zones(health: f64) -> Vec<VehicleZone> {
    vec![
        cab(LASTING),
        pane_in(
            [0.0, PANE_Y, 0.0],
            [CAB_SIZE[0], PANE_SIZE[1], PANE_SIZE[2]],
            CAB_FRONT_Z,
            0.03,
            health,
            None,
        ),
    ]
}

/// A gun at the truck's right, `RANGE_M` from the cab's side wall, firing west (yaw 90,
/// along -x), level: its round crosses the plane x = 1 of the truck's own frame (the cab's
/// right side wall) at the depth `z` of the truck's frame, over the glass's middle
/// (y = PANE_Y). It stands on the ground; its muzzle height is over its own position.
fn side_gun_at(w: &mut gamecraft_world::World, base: [f64; 3], name: &str, z: f64) {
    let launcher = heavy(0.0);
    let d = aim_direction(90.0, 0.0);
    let mut launcher = launcher;
    launcher.muzzle_height_m = base[1] + PANE_Y - GROUND;
    let at = [
        base[0] + CAB_SIZE[0] / 2.0 - d[0] * RANGE_M,
        GROUND,
        base[2] + z - d[2] * RANGE_M,
    ];
    add_gun(w, name, at, launcher);
}

/// The depth of the middle of the sunk glass of the edge zones.
const EDGE_GLASS_MID_Z: f64 = CAB_FRONT_Z + 0.03 + PANE_SIZE[2] / 2.0;
/// How far behind the glass's back the round of the side wall's strip passes: clear of the
/// turn that 17 mm of armour gives a round (2 mrad a millimetre, 34 mrad in all).
const BESIDE_GLASS_M: f64 = 0.02;

#[test]
fn a_pane_to_the_cab_s_side_and_a_round_from_there_is_the_wall_paid_once() {
    // The windscreen reaches to the cab's sides: the strip of each side wall that is as thick
    // as the glass lies beside the pane's thickness. A round from the right crosses that strip
    // behind the glass and goes on into the cab without touching the glass: the side wall is
    // paid once, as any wall is. Before, the footprint alone made a hole of
    // that strip: free armour from the side, wherever a pane reaches to the edge of its wall.
    let (mut sim, car) = scene(edge_zones(LASTING), false, |w, base| {
        side_gun_at(
            w,
            base,
            "behind",
            EDGE_GLASS_MID_Z + PANE_SIZE[2] / 2.0 + BESIDE_GLASS_M,
        );
    });
    let behind = named(&sim, "behind");
    let events = shoot(&mut sim, behind, 90.0, 0.0);
    let got = mets(&events);
    // The wall is paid once, and first: the strip beside the glass is no hole. The round,
    // turned by the armour, may graze the glass's back as it goes on: a ricochet, that pays
    // nothing more.
    assert_eq!(got.first(), Some(&paid("cab")), "{:?}", names(&events));
    assert_eq!(
        got.iter().filter(|met| met.zone == "cab").count(),
        1,
        "{:?}",
        names(&events)
    );
    assert!(!got.iter().any(|met| met.zone == "windscreen" && met.paid));
    let taken = damage(&events, "cab");
    assert!(
        close(taken, heavy_damage_through(WALL_MM), 3.0),
        "what one wall costs: {taken}"
    );
    assert_eq!(health(&sim, car, "windscreen"), LASTING);
    assert_eq!(health(&sim, car, "cab"), LASTING - taken);
}

#[test]
fn a_pane_to_the_cab_s_side_met_in_its_thickness_is_the_glass_paid_once() {
    // The same round from the right, through the middle of the glass's thickness. The pane's
    // side is on the cab's side wall, a face the two share, and the opening wins it as a
    // flush pane does: the glass is met first and paid along its thickness, 17 mm of it,
    // once; the wall behind it is crossed in the opening, for nothing. A pane to the edge of
    // its wall is a pane there as anywhere else, not a hole beside the glass.
    let (mut sim, car) = scene(edge_zones(LASTING), false, |w, base| {
        side_gun_at(w, base, "through", EDGE_GLASS_MID_Z);
    });
    let through = named(&sim, "through");
    let events = shoot(&mut sim, through, 90.0, 0.0);
    assert_eq!(
        mets(&events),
        vec![paid("windscreen"), hole("cab")],
        "{:?}",
        names(&events)
    );
    let taken = damage(&events, "windscreen");
    assert!(
        close(taken, heavy_damage_through(PANE_SIZE[2] * 1000.0), 3.0),
        "along its thickness: {taken}"
    );
    assert_eq!(health(&sim, car, "windscreen"), LASTING - taken);
    assert_eq!(health(&sim, car, "cab"), LASTING, "the wall is not paid");
    // On through the cab, and out of its far side.
    if let Some(end) = stop(&events) {
        assert_ne!(end.target, Some(car), "{end:?}");
    }
}

#[test]
fn a_pane_to_the_cab_s_side_shot_out_is_a_hole_for_the_glass_and_no_hole_in_the_side_wall() {
    // The pane shot out from the front is a hole for exactly the lines that went through the
    // glass. The side wall beside its thickness is whole: the same round from the right,
    // behind the glass, is paid the wall once, as with the glass in.
    let (mut sim, car) = scene(edge_zones(100.0), false, |w, base| {
        front_gun(w, "front", base, heavy(0.0), 0.0, PANE_Y);
        side_gun_at(
            w,
            base,
            "behind",
            EDGE_GLASS_MID_Z + PANE_SIZE[2] / 2.0 + BESIDE_GLASS_M,
        );
    });
    let front = named(&sim, "front");
    let events = shoot(&mut sim, front, SOUTH, 0.0);
    // The pane is sunk 3 cm: the front wall is crossed in it, for nothing, then the glass.
    assert_eq!(
        mets(&events),
        vec![hole("cab"), paid("windscreen")],
        "{:?}",
        names(&events)
    );
    assert_eq!(health(&sim, car, "windscreen"), 0.0, "shot out");
    let cab_whole = health(&sim, car, "cab");
    let behind = named(&sim, "behind");
    let events = shoot(&mut sim, behind, 90.0, 0.0);
    let got = mets(&events);
    // The hole is where the glass was, and the round, turned by the wall, goes on through
    // it for nothing. The side wall beside its thickness is whole, and paid once.
    assert_eq!(got.first(), Some(&paid("cab")), "{:?}", names(&events));
    assert_eq!(got.iter().filter(|met| met.zone == "cab").count(), 1);
    assert!(!got.iter().any(|met| met.zone == "windscreen" && met.paid));
    let taken = damage(&events, "cab");
    assert!(close(taken, heavy_damage_through(WALL_MM), 3.0), "{taken}");
    assert_eq!(health(&sim, car, "cab"), cab_whole - taken);
    // Mended, the glass is back and the side wall is a wall still.
    assert_eq!(
        sim.repair_vehicle(car, Some(1)).unwrap(),
        vec!["windscreen"]
    );
    let behind = named(&sim, "behind");
    let events = shoot(&mut sim, behind, 90.0, 0.0);
    let got = mets(&events);
    assert_eq!(got.first(), Some(&paid("cab")), "{:?}", names(&events));
    assert!(!got.iter().any(|met| met.zone == "windscreen" && met.paid));
    assert_eq!(
        health(&sim, car, "windscreen"),
        100.0,
        "the strip beside the glass is no glass to pay"
    );
}

/// An input record that looks at `yaw_deg` and `pitch_deg`.
fn look(yaw_deg: f64, pitch_deg: f64) -> Input {
    Input {
        yaw_deg,
        pitch_deg,
        ..Input::default()
    }
}

#[test]
fn a_windscreen_under_the_ring_s_node_turns_with_its_wall() {
    // A turret on the ring with its windscreen in its front wall, both under the ring's node.
    // A gun ahead of the truck and one to its left, both over the windscreen's middle.
    let turret = |on: Option<&str>| crew_box(TURRET_AT, TURRET_SIZE, LASTING, on);
    let glass = |on: Option<&str>| {
        pane_in(
            [0.0, TURRET_PANE_Y, 0.0],
            TURRET_PANE_SIZE,
            TURRET_FRONT_Z,
            0.0,
            LASTING,
            on,
        )
    };
    let (mut sim, car) = scene(
        vec![turret(Some("ring")), glass(Some("ring"))],
        true,
        |w, base| {
            add_body(
                w,
                "gunner",
                over(base, [GUNNER_EXIT[0], GROUND - base[1], GUNNER_EXIT[2]]),
            );
            gun_at(
                w,
                "front",
                base,
                heavy(0.0),
                [0.0, TURRET_PANE_Y],
                TURRET_FRONT_Z,
                (SOUTH, 0.0),
            );
            gun_at(
                w,
                "left",
                base,
                heavy(0.0),
                [-TURRET_SIZE[0] / 2.0, TURRET_PANE_Y],
                TRUNNION[2],
                (270.0, 0.0),
            );
        },
    );
    // The zones as the document has them: the windscreen opens the turret and hangs under
    // the ring's node, as the turret does.
    let vehicle = sim.world().entity(car).unwrap().vehicle().unwrap();
    assert_eq!(vehicle.zones[0].on.as_deref(), Some("ring"));
    assert_eq!(vehicle.zones[1].opens.as_deref(), Some("cab"));
    assert_eq!(vehicle.zones[1].on.as_deref(), Some("ring"));
    // At rest the windscreen is ahead: a round from the front pays it and not the turret. A
    // zone of the hull where the turret is would be paid: the round over the turret's middle
    // from the left finds no zone at all, as the hull has none there.
    let front = named(&sim, "front");
    let events = shoot(&mut sim, front, SOUTH, 0.0);
    assert_eq!(
        mets(&events),
        vec![paid("windscreen"), hole("cab")],
        "{:?}",
        names(&events)
    );
    // The gunner sits and turns the ring a quarter to the left: the windscreen and its wall
    // turned with it. The left gun's round now pays the windscreen alone; the front is bare
    // wall, where the round pays the turret.
    let gunner = named(&sim, "gunner");
    sim.enter(gunner, car, Some("gunner")).unwrap();
    sim.set_input(gunner, look(90.0, 0.0)).unwrap();
    sim.step(12 * 60);
    sim.take_events();
    let state = sim.mount(car, 0).unwrap();
    assert!(close(state.bearing_deg, 90.0, 1e-6), "{state:?}");
    let cab_health = health(&sim, car, "cab");
    let left = named(&sim, "left");
    let events = shoot(&mut sim, left, 270.0, 0.0);
    assert_eq!(
        mets(&events),
        vec![paid("windscreen"), hole("cab")],
        "{:?}",
        names(&events)
    );
    assert_eq!(
        health(&sim, car, "cab"),
        cab_health,
        "the wall in the opening is not paid"
    );
    let front = named(&sim, "front");
    let events = shoot(&mut sim, front, SOUTH, 0.0);
    assert_eq!(
        mets(&events),
        vec![paid("cab")],
        "the windscreen turned away: {:?}",
        names(&events)
    );
    assert!(
        health(&sim, car, "cab") < cab_health,
        "the bare wall is paid"
    );
}

/// An axis-aligned box in the truck's own frame: where it begins and ends on each axis.
type Box3 = [[f64; 3]; 2];

fn box_of(at: [f64; 3], size: [f64; 3]) -> Box3 {
    let mut box_ = [[0.0; 3]; 2];
    for axis in 0..3 {
        box_[0][axis] = at[axis] - size[axis] / 2.0;
        box_[1][axis] = at[axis] + size[axis] / 2.0;
    }
    box_
}

fn cab_box() -> Box3 {
    box_of(CAB_AT, CAB_SIZE)
}

fn pane_box(sunk_m: f64) -> Box3 {
    box_of(
        [0.0, PANE_Y, CAB_FRONT_Z + sunk_m + PANE_SIZE[2] / 2.0],
        PANE_SIZE,
    )
}

/// Where a ray from `o` along the unit `d` enters a box and where it leaves it, by its three
/// slabs one after the other: the parameter it enters at and the axis of the face it enters
/// by (`None` from inside), and the parameter it leaves at; `None` when it misses.
fn slab(o: [f64; 3], d: [f64; 3], [lo, hi]: Box3) -> Option<(Option<(f64, usize)>, f64)> {
    let (mut enter, mut leave) = (f64::NEG_INFINITY, f64::INFINITY);
    let mut axis = None;
    for a in 0..3 {
        if d[a] == 0.0 {
            if o[a] < lo[a] || o[a] > hi[a] {
                return None;
            }
            continue;
        }
        let (near, far) = if d[a] > 0.0 {
            (lo[a], hi[a])
        } else {
            (hi[a], lo[a])
        };
        let (t_near, t_far) = ((near - o[a]) / d[a], (far - o[a]) / d[a]);
        if t_near > enter {
            enter = t_near;
            axis = Some(a);
        }
        if t_far < leave {
            leave = t_far;
        }
    }
    if enter > leave || leave < 0.0 {
        return None;
    }
    Some(((enter > 0.0).then_some((enter, axis.unwrap_or(0))), leave))
}

/// A crossing too near the edge of the glass to say which side of it a round takes that drops
/// half a millimetre on its way and is turned a degree or two by the armour it pays.
const TOO_CLOSE_M: f64 = 0.004;
/// The zones of the tests say nothing of `ricochet_deg`, so they take the default: a round
/// whose path makes an angle with the face it meets below this bounces off it.
const RICOCHET_DEG: f64 = 20.0;

/// How far `p` is, on the axes other than `skip`, from the nearer face of the box on each.
fn from_edge(p: [f64; 3], skip: usize, [lo, hi]: Box3) -> f64 {
    (0..3)
        .filter(|a| *a != skip)
        .map(|a| (p[a] - lo[a]).abs().min((p[a] - hi[a]).abs()))
        .fold(f64::INFINITY, f64::min)
}

/// What a round with a card of `card_mm` meets from `o` along the unit `d`, in the truck's
/// own frame, by the geometry of the cab and of the windscreen sunk `sunk_m` into its front
/// wall: the `vehicle_hit` events it must give, in order, and whether its flight ends in the
/// truck. `Err` when the ray comes too near the edge of the glass to say.
fn oracle(
    o: [f64; 3],
    d: [f64; 3],
    sunk_m: f64,
    card_mm: f64,
) -> Result<(Vec<Met>, bool), &'static str> {
    let cab = cab_box();
    let pane = pane_box(sunk_m);
    let at = |t: f64| [o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t];
    // The armour along the round's path through the face it enters: thicker as it is more
    // oblique, and never through a face it lies in.
    let along = |axis: usize| {
        let cos = d[axis].abs();
        if cos >= 0.02 {
            WALL_MM / cos
        } else {
            f64::INFINITY
        }
    };
    let goes = |mm: f64| card_mm >= mm;
    let cab_slab = slab(o, d, cab);
    let pane_slab = slab(o, d, pane);
    // The glass, too near its edge to say whether the round is in it.
    if let Some((Some((t, axis)), _)) = pane_slab
        && from_edge(at(t), axis, pane) < TOO_CLOSE_M
    {
        return Err("the round enters the glass too near its edge");
    }
    if pane_slab.is_none() {
        let [[x0, y0, z0], [x1, y1, z1]] = pane;
        let grown = [
            [x0 - TOO_CLOSE_M, y0 - TOO_CLOSE_M, z0 - TOO_CLOSE_M],
            [x1 + TOO_CLOSE_M, y1 + TOO_CLOSE_M, z1 + TOO_CLOSE_M],
        ];
        if slab(o, d, grown).is_some() {
            return Err("the round grazes the glass");
        }
    }
    // The wall's face, where the round comes into the cab; too near the glass's footprint.
    let cab_entry = cab_slab.and_then(|(entry, _)| entry);
    if let Some((t, axis)) = cab_entry {
        let p = at(t);
        if axis == 2 && from_edge(p, 2, pane) < TOO_CLOSE_M {
            return Err("the round crosses the wall too near the glass");
        }
    }
    // In the opening where the face is the front wall's and the round's own line meets the
    // glass within the wall: the point where it crosses the face lies in the glass's
    // footprint, and the line, from there forward or back, comes into the glass's box within
    // `OPENING_NEAR_WALL_M` of the face along its path (what the slant makes of it: a round
    // at `angle` to the face's normal travels that far through the wall). A round that
    // crosses the face within the footprint and misses the glass pays the wall.
    let in_opening = |p: [f64; 3], t_wall: f64, axis: usize| {
        if axis != 2 {
            return false;
        }
        let within = p[0] >= pane[0][0]
            && p[0] <= pane[1][0]
            && p[1] >= pane[0][1]
            && p[1] <= pane[1][1]
            && pane[0][2] <= cab[0][2] + OPENING_NEAR_WALL_M
            && pane[1][2] >= cab[0][2] - OPENING_NEAR_WALL_M;
        let within_reach = |t: f64| {
            let reach = OPENING_NEAR_WALL_M / d[2].abs().max(0.02);
            (t - t_wall).abs() <= reach
        };
        within
            && pane_slab.is_some_and(|(entry, leave)| {
                let t_glass = entry.map_or(leave, |(t, _)| t);
                within_reach(t_glass)
            })
    };
    // What the round comes into first along its way, with the axis of the face it enters by;
    // a glass flush with the wall is met first where the two are as far.
    let mut order: Vec<(f64, bool, usize)> = Vec::new();
    if let Some((t, axis)) = cab_entry {
        order.push((t + 1e-9, true, axis));
    }
    if let Some((t, axis)) = pane_slab.and_then(|(entry, _)| entry) {
        order.push((t, false, axis));
    }
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut met = Vec::new();
    for (t, is_cab, axis) in order {
        let ricochet = Met {
            zone: if is_cab { "cab" } else { "windscreen" },
            outcome: VehicleOutcome::Ricochet,
            paid: false,
        };
        // A hole never bounces; a wall paid or not bounces when its path is near enough in
        // the face: the angle between them, in degrees.
        let angle_deg = d[axis].abs().pasin().to_degrees();
        if is_cab {
            if in_opening(at(t), t, axis) {
                met.push(hole("cab"));
            } else if angle_deg < RICOCHET_DEG {
                met.push(ricochet);
            } else if goes(along(axis)) {
                met.push(paid("cab"));
            } else {
                met.push(stopped("cab"));
                return Ok((met, true));
            }
        } else if angle_deg < RICOCHET_DEG {
            met.push(ricochet);
        } else if goes(along(axis)) {
            met.push(paid("windscreen"));
        } else {
            met.push(stopped("windscreen"));
            return Ok((met, true));
        }
    }
    Ok((met, false))
}

/// How near an opening's box may stand from the face of the wall it is in, on either side
/// (`gamecraft_sim::OPENING_IN_WALL_M`).
const OPENING_NEAR_WALL_M: f64 = 0.05;

/// How far a gun of the sweep stands from the wall it shoots at, along its aim.
const SWEEP_RANGE_M: f64 = 3.0;

/// A seeded round of the sweep: where it starts and how it flies, in the truck's own frame.
struct Ray {
    from: [f64; 3],
    dir: [f64; 3],
    yaw: f64,
    pitch: f64,
}

/// A seeded round from outside, into the cab's front wall, or from inside the cab, out
/// through it.
fn ray(rng: &mut Rng, from_inside: bool) -> Ray {
    let slant = rng.range(-35.0, 35.0);
    let pitch = rng.range(-5.0, 5.0);
    let yaw = if from_inside { -slant } else { 180.0 + slant };
    let dir = aim_direction(yaw, pitch);
    let from = if from_inside {
        [
            rng.range(-0.95, 0.95),
            rng.range(0.15, 0.95),
            rng.range(-0.3, 0.85),
        ]
    } else {
        let target = [rng.range(-0.9, 0.9), rng.range(0.3, 0.95)];
        [
            target[0] - dir[0] * SWEEP_RANGE_M,
            target[1] - dir[1] * SWEEP_RANGE_M,
            CAB_FRONT_Z - dir[2] * SWEEP_RANGE_M,
        ]
    };
    Ray {
        from,
        dir,
        yaw,
        pitch,
    }
}

#[test]
fn over_a_sweep_of_seeded_rounds_the_walk_meets_what_the_two_boxes_say_by_hand() {
    let mut rng = Rng::new(2026_1227);
    let (mut checked, mut too_close) = (0usize, 0usize);
    let mut wrong = Vec::new();
    let mut free = 0usize;
    let rounds = 40;
    for sunk in [0.0, 0.01, 0.03] {
        for heavy_round in [true, false] {
            for from_inside in [false, true] {
                let rays: Vec<Ray> = (0..rounds).map(|_| ray(&mut rng, from_inside)).collect();
                let (mut sim, car) = scene(zones(sunk), false, |w, base| {
                    for (index, ray) in rays.iter().enumerate() {
                        let launcher = if heavy_round { heavy(0.0) } else { light(0.0) };
                        inside_gun(w, &format!("sweep{index}"), base, launcher, ray.from);
                    }
                });
                let mut guns: Vec<EntityId> = Vec::new();
                for index in 0..rounds {
                    guns.push(named(&sim, &format!("sweep{index}")));
                }
                for (index, ray) in rays.iter().enumerate() {
                    let case = format!(
                        "sunk {sunk}, heavy {heavy_round}, from inside {from_inside}, round \
                         {index}: from {:?} along {:?}",
                        ray.from, ray.dir
                    );
                    let (expected, ends_in_truck) = match oracle(
                        ray.from,
                        ray.dir,
                        sunk,
                        if heavy_round { HEAVY_MM } else { LIGHT_MM },
                    ) {
                        Ok(found) => found,
                        Err(why) => {
                            too_close += 1;
                            let _ = why;
                            continue;
                        }
                    };
                    let events = shoot(&mut sim, guns[index], ray.yaw, ray.pitch);
                    let got = mets(&events);
                    checked += 1;
                    if got != expected {
                        wrong.push(format!("{case}: {got:?}, not {expected:?}"));
                        continue;
                    }
                    let ended = stop(&events).is_some_and(|s| s.target == Some(car));
                    if ended != ends_in_truck {
                        wrong.push(format!(
                            "{case}: ends in the truck {ended}, not {ends_in_truck}"
                        ));
                    }
                    // Never two walls, never none: each zone is paid at most once, and the
                    // cab is never both crossed in the opening and paid.
                    for zone in ["cab", "windscreen"] {
                        let times = got.iter().filter(|m| m.zone == zone && m.paid).count();
                        if times > 1 {
                            wrong.push(format!("{case}: {zone} paid {times} times"));
                        }
                    }
                    if got.iter().any(|m| m.zone == "cab" && m.paid)
                        && got.iter().any(|m| m.zone == "cab" && !m.paid)
                    {
                        wrong.push(format!(
                            "{case}: the cab is crossed in the opening and paid"
                        ));
                    }
                    // Never none: a round from outside that came through the cab's front wall
                    // into the cab paid for it, the glass or the wall. A round that went in
                    // through the wall as through a hole and went on, having paid nothing at
                    // all, is free armour: counted, and 0. A round that ended in the wall or
                    // in the glass paid by stopping there, with all it had.
                    let into_cab = got.iter().any(|m| m.zone == "cab" && !m.paid);
                    let ended = stop(&events).is_some();
                    if into_cab && !ended && !got.iter().any(|m| m.paid) {
                        free += 1;
                        wrong.push(format!("{case}: into the cab and paid nothing"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} of {checked}: {wrong:#?}", wrong.len());
    assert!(
        checked > 350,
        "{checked} rounds checked of 480, {too_close} too close to call"
    );
    assert_eq!(free, 0, "a round into the cab paid nothing");
}
