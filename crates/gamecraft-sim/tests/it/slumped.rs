//! Who goes down in a seat slumps in it (`docs/design/physics.md`, *Seats*, *A body in a
//! seat*; 2026-12-28): the body stays where the seat puts it until it is up again or
//! something takes it out. Its capsule, up or down, is the seated one, upright over the
//! seat's base to a little over its seated eyes, and every reader of the body takes it there:
//! a round, a query, the eye, the chest others aim at, and a medic's reach. Until then a body
//! that went down in a seat was hit and drawn as one that fell on its side from the seat's
//! base, through the wall of the car.
//!
//! The car here is a floor on wheels with no walls, so a round reaches the seat from every
//! side: the seat says where its cushion is, 0.45 m over the floor, so the one in it sits
//! with its eyes 1.164 m over the floor and is hit from the floor to 1.364 m over it.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::{EventKind, Groups, Met, Sim, Treat};
use gamecraft_world::{
    Body, Character, Component, Container, EntityDraft, EntityId, Health, Incapacitation, Item,
    Launcher, Seat, Shape, ShapeKind, Slot, Terrain, TerrainSource, Treatment, TreatmentKind,
    Vehicle, Wheel, World,
};

const GROUND: f64 = 0.0;
/// The car's floor: 1.8 m wide, a hand thick, 4 m long, its base at the entity's position.
const FLOOR: [f64; 3] = [1.8, 0.1, 4.0];
const REST_M: f64 = 0.3;
const RADIUS_M: f64 = 0.35;
/// The floor's base is this far up: its wheels just touch the ground.
const START_Y: f64 = GROUND + REST_M + RADIUS_M;
const MASS_KG: f64 = 1200.0;
const WHEELBASE_M: f64 = 2.6;
/// The driver's seat, in the car's own frame, and its cushion: 0.45 m over the floor.
const SEAT: [f64; 3] = [-0.4, 0.0, -0.5];
const CUSHION: [f64; 3] = [-0.4, 0.45, -0.5];
const EXIT: [f64; 3] = [-1.6, 0.0, -0.5];
const CAR_AT: [f64; 3] = [0.0, START_Y, 0.0];
const DRIVER_AT: [f64; 3] = [-1.6, GROUND, 0.5];
/// How far the eyes of the one in the seat are over the floor ([`gamecraft_world::Seat::seated_eye`]):
/// the cushion and the rise of a sitting body's eyes.
const SEATED_EYE_M: f64 = 0.45 + (1.65 - 0.52 * 1.8);
/// Where a gun firing east stands: 10 m west of the car.
const GUN_X: f64 = -10.0;
/// The west end of the axis of a body lying on its side from the seat towards its left: the
/// seat's x less the character's height.
const LYING_WEST_X: f64 = SEAT[0] - 1.8;

/// The base of the one in the seat: its position, which the seat puts it at.
fn floor_of(sim: &Sim, driver: EntityId) -> f64 {
    sim.world().entity(driver).unwrap().position[1]
}

/// Where things are over the ground once the car has settled (its springs give a little
/// under its weight): the floor of the car, and from it the heights the rounds leave at.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Heights {
    /// The floor of the car: the base of the one in the seat.
    floor: f64,
}

impl Heights {
    /// The crown of the one in the seat, as a round meets it: a little over its eyes.
    fn crown(&self) -> f64 {
        self.floor + SEATED_EYE_M + gamecraft_sim::SEATED_CAPSULE_OVER_EYE_M
    }
    /// The chest of the one that sits: 0.48 m under its eyes (a standing body's chest is that
    /// under its eyes). Over a body lying on its side at the seat, which reaches 0.6 m over
    /// the floor at the most.
    fn chest(&self) -> f64 {
        self.floor + SEATED_EYE_M - 0.48
    }
    /// The axis of a body lying on its side from the seat: a radius over the floor.
    fn lying(&self) -> f64 {
        self.floor + 0.3
    }
}

const EVERYWHERE: Groups = Groups::EVERYWHERE;

/// A big flat plain without wind.
fn plain() -> World {
    let mut world = World::new("the slumped driver's road", 2026_1228);
    world.terrain = Some(Terrain {
        size_m: 2048.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: GROUND },
        ..Terrain::default()
    });
    world.environment.wind_speed_mps = 0.0;
    world
}

/// The block that leaves a character at 0 health down and alive for a minute, and brings
/// it back with half its health.
fn block() -> Incapacitation {
    Incapacitation {
        enabled: true,
        bleed_out_s: 60.0,
        revive_health: 0.5,
        die_above_damage: None,
    }
}

/// A health of 100, down and alive at 0 where `alive` says so, dead at once where it does not.
fn health(alive: bool) -> Health {
    Health {
        max: 100.0,
        current: 100.0,
        armor: 0.0,
        blood_volume_ml: None,
        bleed_down_share: None,
        incapacitation: alive.then(block),
    }
}

/// A character at `at` with `health`.
fn person(world: &mut World, name: &str, at: [f64; 3], health: Health) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components: vec![
                Component::Character(Character::default()),
                Component::Health(health),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A medic at `at`, its kit holding a reviver. The medic.
fn medic(world: &mut World, at: [f64; 3]) -> EntityId {
    let reviver = world
        .add_entity(EntityDraft {
            name: "Reviver".into(),
            position: [20.0, GROUND, 20.0],
            components: vec![
                Component::Item(Item::default()),
                Component::Treatment(Treatment {
                    kind: TreatmentKind::Revive,
                    applies_to: None,
                    duration_s: 2.0,
                    stop_share: None,
                    function_share: None,
                    health_per_s: None,
                    blood_ml_per_s: None,
                    up_to: None,
                    revive_health: None,
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let id = world
        .add_entity(EntityDraft {
            name: "medic".into(),
            position: at,
            components: vec![
                Component::Character(Character::default()),
                Component::Health(health(false)),
                Component::Container(Container {
                    slots: vec![Slot::named("kit")],
                    ..Container::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    world.stow(reviver, id, "kit").unwrap();
    id
}

/// A gun on a post at `at` whose round leaves `height` up: a round without spread, 1710 J at
/// the muzzle, that uses up the health of a body of 100 at once and stops in the first body
/// it meets.
fn gun(world: &mut World, at: [f64; 3], height: f64) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "gun".into(),
            position: at,
            components: vec![Component::Launcher(Launcher {
                muzzle_velocity_mps: 922.0,
                mass_kg: 0.00402,
                ballistic_coefficient: 135.0,
                dispersion_mrad: 0.0,
                rate_s: 0.1,
                magazine: 30,
                reload_s: 2.5,
                damage_per_joule: 0.1,
                muzzle_height_m: height,
                max_flight_s: 10.0,
                sound_range_m: 0.0,
                diameter_mm: Some(5.7),
                ..Launcher::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The floor on wheels with one driver's seat that has a cushion.
fn car(world: &mut World) -> EntityId {
    let front = |x: f64| Wheel {
        steer: true,
        ..Wheel::at([x, 0.0, -WHEELBASE_M / 2.0])
    };
    let rear = |x: f64| Wheel {
        drive: true,
        ..Wheel::at([x, 0.0, WHEELBASE_M / 2.0])
    };
    let mut seat = Seat::at("driver", SEAT, EXIT).with_cushion(CUSHION, None);
    seat.role = "driver".into();
    world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: CAR_AT,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: FLOOR,
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(MASS_KG)),
                Component::Vehicle(Vehicle {
                    wheels: vec![front(-0.8), front(0.8), rear(-0.8), rear(0.8)],
                    seats: vec![seat],
                    ..Vehicle::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// How high the floor of the car in `world` stands once the car has settled: a simulation of
/// the world stepped until it rests, and the car's position.
fn settled(world: &World) -> Heights {
    let mut sim = Sim::new(world.clone()).unwrap();
    sim.step(60);
    let car = sim
        .world()
        .entities()
        .find(|entity| entity.vehicle().is_some())
        .expect("the car");
    Heights {
        floor: car.position[1],
    }
}

/// The guns of a scene: where each stands, and the height its round leaves at.
type Guns = Vec<([f64; 3], f64)>;

/// The scene: the plain, the car at the origin, the driver (`alive`: its health goes down and
/// alive at 0) in its seat, as many guns as `guns` makes for the settled floor (where, and
/// the height their round leaves at) and a medic where `medic_at` says. Settled. The
/// simulation, the car, the driver, the guns and the medic.
fn scene(
    guns: &dyn Fn(&Heights) -> Guns,
    medic_at: Option<[f64; 3]>,
    alive: bool,
) -> (Sim, EntityId, EntityId, Vec<EntityId>, Option<EntityId>) {
    let mut world = plain();
    let car = car(&mut world);
    let heights = settled(&world);
    let driver = person(&mut world, "driver", DRIVER_AT, health(alive));
    let guns: Vec<EntityId> = guns(&heights)
        .into_iter()
        .map(|(at, height)| gun(&mut world, at, height))
        .collect();
    let medic = medic_at.map(|at| medic(&mut world, at));
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    sim.enter(driver, car, Some("driver")).unwrap();
    sim.step(5);
    (sim, car, driver, guns, medic)
}

/// The first round of `gun`, fired towards `yaw_deg`; what it hit, and where.
fn shot(sim: &mut Sim, gun: EntityId, yaw_deg: f64) -> Vec<(Option<EntityId>, [f64; 3])> {
    // The gun fires a round every 0.1 s: a second shot waits for it.
    sim.step(8);
    sim.take_events();
    sim.fire(gun, Some(yaw_deg), Some(0.0)).unwrap();
    let mut out = Vec::new();
    for _ in 0..60 {
        sim.step(1);
        for event in sim.take_events() {
            if let EventKind::Hit {
                target: Some(who),
                point,
                ..
            } = event.kind
            {
                out.push((Some(who), point));
            }
        }
        if !out.is_empty() {
            break;
        }
    }
    out
}

/// Sets the driver's health to `current` by a command between two ticks.
fn set_health(sim: &mut Sim, who: EntityId, current: f64) {
    let mut world = sim.world().clone();
    world.entity_mut(who).unwrap().health_mut().unwrap().current = current;
    sim.replace_world(world).unwrap();
    sim.step(1);
}

/// Takes the driver's health by a command between two ticks: down where its block leaves it
/// alive, dead at once where it has none. It stays in its seat.
fn down_by_a_command(sim: &mut Sim, who: EntityId) {
    set_health(sim, who, 0.0);
    assert!(sim.world().entity(who).unwrap().is_down(), "down");
    assert!(sim.seated(who).is_some(), "and still in its seat");
}

#[test]
fn a_round_through_the_door_at_the_height_of_the_seated_chest_hits_a_driver_that_is_down() {
    // From the west, through where the door is, at the height of the chest of the one in the
    // seat.
    let (mut sim, _, driver, guns, _) = scene(
        &|h| vec![([GUN_X, GROUND, SEAT[2]], h.chest())],
        None,
        false,
    );
    let gun = guns[0];
    let heights = Heights {
        floor: floor_of(&sim, driver),
    };
    assert!(
        (heights.floor - START_Y).abs() < 0.2,
        "the floor settles near where it spawned: {}",
        heights.floor
    );
    let eye = sim.eye(driver).unwrap();
    assert!(
        (eye[1] - (heights.floor + SEATED_EYE_M)).abs() < 1e-6,
        "the one in the seat has its eyes where the cushion puts them: {eye:?}"
    );
    // The first round takes the driver down in its seat.
    let hits = shot(&mut sim, gun, 270.0);
    assert!(
        hits.iter().any(|(who, _)| *who == Some(driver)),
        "the round meets the driver in its seat: {hits:?}"
    );
    assert!(sim.is_dead(driver), "dead at once");
    assert!(sim.seated(driver).is_some(), "it stays in its seat");
    // The second, the same way, meets the body where it slumps: in the seat, and nowhere
    // else. (Until 2026-12-28 the body lay on its side from the seat, 0.6 m over the floor at
    // the most, and the round passed over it.)
    let hits = shot(&mut sim, gun, 270.0);
    let met = hits
        .iter()
        .find(|(who, _)| *who == Some(driver))
        .map(|(_, point)| *point)
        .unwrap_or_else(|| panic!("a round at the seated chest meets the dead driver: {hits:?}"));
    assert!(
        (met[0] - (SEAT[0] - 0.3)).abs() < 0.05 && (met[2] - SEAT[2]).abs() < 0.05,
        "at the seat's west side, not outside the car: {met:?}"
    );
    assert!(
        (met[1] - heights.chest()).abs() < 0.05,
        "at the height it left: {met:?}"
    );
}

#[test]
fn a_round_where_the_lying_body_stuck_out_of_the_car_hits_nobody() {
    // From the north, along where a body lying on its side from the seat towards its left
    // would lie: 1.3 m west of the seat, outside the car (its floor ends 0.5 m west of the
    // seat).
    let x = SEAT[0] - 1.3;
    assert!(x < -0.9, "outside the floor: {x}");
    let (mut sim, _, driver, guns, _) =
        scene(&|h| vec![([x, GROUND, -10.0], h.lying())], None, false);
    let gun = guns[0];
    let heights = Heights {
        floor: floor_of(&sim, driver),
    };
    down_by_a_command(&mut sim, driver);
    // The round goes on: nothing of the driver lies there.
    let hits = shot(&mut sim, gun, 180.0);
    assert!(
        !hits.iter().any(|(who, _)| *who == Some(driver)),
        "nothing of the driver lies outside the car: {hits:?}"
    );
    // The one in the seat is still met where it sits: from above, over the seat, at its crown.
    let hit = sim
        .raycast_moving([SEAT[0], 5.0, SEAT[2]], [0.0, -1.0, 0.0], 10.0, EVERYWHERE)
        .expect("the body in the seat is met from above");
    assert_eq!(hit.met, Met::Character(driver), "{:?}", hit.met);
    // (The car rocks a hair in the tick: a centimetre.)
    assert!((hit.point[1] - heights.crown()).abs() < 0.01, "{hit:?}");
    // And nowhere where the body lying on its side was.
    assert_eq!(
        sim.raycast_moving([x, 5.0, SEAT[2]], [0.0, -1.0, 0.0], 10.0, EVERYWHERE),
        None,
        "nothing lies 1.3 m west of the seat"
    );
    assert_eq!(
        sim.raycast_moving(
            [-3.0, heights.chest(), SEAT[2]],
            [1.0, 0.0, 0.0],
            10.0,
            EVERYWHERE
        )
        .map(|hit| hit.met),
        Some(Met::Character(driver)),
        "a level ray at the seated chest meets the body in its seat"
    );
    assert_eq!(
        sim.raycast_moving(
            [-3.0, heights.crown() + 0.3, SEAT[2]],
            [1.0, 0.0, 0.0],
            10.0,
            EVERYWHERE
        ),
        None,
        "and nothing over its crown"
    );
}

#[test]
fn the_head_and_the_chest_of_a_body_that_slumps_in_its_seat_are_lower_than_a_sitting_one_s() {
    let (mut sim, _, driver, _, _) = scene(&|_| Guns::new(), None, true);
    let floor = floor_of(&sim, driver);
    let sitting = sim.eye(driver).unwrap();
    let chest_sitting = sim.aim_point(sim.world().entity(driver).unwrap());
    assert!(
        (sitting[1] - (floor + SEATED_EYE_M)).abs() < 1e-6,
        "{sitting:?}"
    );
    down_by_a_command(&mut sim, driver);
    assert!(sim.downed(driver).is_some(), "down and alive on its clock");
    let slumped = sim.eye(driver).unwrap();
    let chest_slumped = sim.aim_point(sim.world().entity(driver).unwrap());
    // Lower by the one number the engine names, straight down over the seat. (The car rocks
    // a hair in the tick: a centimetre.)
    let drop = gamecraft_sim::SLUMPED_HEAD_DROP_M;
    assert!(
        (sitting[1] - slumped[1] - drop).abs() < 0.01,
        "the head drops by {drop}: {sitting:?} then {slumped:?}"
    );
    assert_eq!(
        [slumped[0], slumped[2]],
        [sitting[0], sitting[2]],
        "over the seat"
    );
    assert!(
        chest_slumped[1] < chest_sitting[1] - 0.05 && chest_slumped[1] > slumped[1] - 0.5,
        "the chest goes with the torso, under the head: {chest_sitting:?} then {chest_slumped:?}, eyes {slumped:?}"
    );
    // The body of the one in the seat, as a cover query and perception take it.
    let body = sim
        .seated_body(driver)
        .expect("a seat with a cushion gives its occupant's body");
    assert_eq!(body.eye, slumped);
    assert_eq!(body.chest, chest_slumped);
    // Up again (a command between two ticks), the head is where it sat.
    set_health(&mut sim, driver, 100.0);
    let near = |a: [f64; 3], b: [f64; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 0.01);
    assert!(
        near(sim.eye(driver).unwrap(), sitting),
        "the head is back where it sat: {:?} then {:?}",
        sim.eye(driver).unwrap(),
        sitting
    );
    assert!(near(
        sim.aim_point(sim.world().entity(driver).unwrap()),
        chest_sitting
    ));
}

#[test]
fn a_medic_reaches_a_body_that_slumps_in_its_seat_at_its_seat_and_nowhere_else() {
    // Beside the car, within reach of the seat: the medic treats the driver where it slumps.
    let (mut sim, _, driver, _, medic) =
        scene(&|_| Guns::new(), Some([-1.9, GROUND, SEAT[2]]), true);
    let medic = medic.expect("the scene has its medic");
    down_by_a_command(&mut sim, driver);
    sim.treat(medic, Treat::with_item(driver, None, "Reviver"))
        .expect("the medic beside the car reaches the body in the seat");
    // Farther off than the seat but near where a body lying on its side from it would end:
    // out of reach, as nothing lies there.
    let (mut sim, _, driver, _, medic) = scene(
        &|_| Guns::new(),
        Some([LYING_WEST_X - 0.6, GROUND, SEAT[2]]),
        true,
    );
    let medic = medic.expect("the scene has its medic");
    down_by_a_command(&mut sim, driver);
    let refused = sim
        .treat(medic, Treat::with_item(driver, None, "Reviver"))
        .expect_err("nothing of the driver lies where a body on its side would end");
    assert!(
        refused.to_string().contains("reach"),
        "said to be out of reach: {refused}"
    );
}

#[test]
fn a_living_driver_is_hit_as_one_that_sits() {
    // Over the crown of the one in the seat a round passes; at its eyes it is met. (Until
    // 2026-12-28 a body in a seat was hit as one standing on it, to its full height.)
    let (mut sim, _, driver, guns, _) = scene(
        &|h| {
            vec![
                ([GUN_X, GROUND, SEAT[2]], h.crown() + 0.15),
                ([GUN_X - 2.0, GROUND, SEAT[2]], h.floor + SEATED_EYE_M),
            ]
        },
        None,
        false,
    );
    assert_eq!(shot(&mut sim, guns[0], 270.0), vec![], "over the crown");
    let hits = shot(&mut sim, guns[1], 270.0);
    assert!(
        hits.iter().any(|(who, _)| *who == Some(driver)),
        "at its eyes: {hits:?}"
    );
}

/// A world as [`scene`] makes it with a seat whose `eye` is where `eye` says (a seat without a
/// cushion, so the `eye` is all it has), its vehicle turned as `tilt` says, and its driver
/// down in its seat. The simulation, the driver and the gun.
fn tilted(eye: [f64; 3], tilt: Option<(f64, f64)>) -> (Sim, EntityId, EntityId) {
    let mut world = plain();
    let car = car(&mut world);
    {
        let vehicle = world.entity_mut(car).unwrap();
        let seat = &mut vehicle.vehicle_mut().unwrap().seats[0];
        seat.cushion = None;
        seat.eye = Some(eye);
        if let Some((pitch, roll)) = tilt {
            vehicle.pitch_deg = pitch;
            entity_roll(vehicle, roll);
        }
    }
    let driver = person(&mut world, "driver", DRIVER_AT, health(false));
    let gun = gun(&mut world, [GUN_X, GROUND, SEAT[2]], 1.0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(5);
    sim.enter(driver, car, Some("driver")).unwrap();
    sim.step(5);
    (sim, driver, gun)
}

/// The entity's roll, as its orientation keeps it.
fn entity_roll(entity: &mut gamecraft_world::Entity, roll: f64) {
    entity.set_orientation(gamecraft_math::Orientation {
        yaw_deg: entity.rotation_y_deg,
        pitch_deg: entity.pitch_deg,
        roll_deg: roll,
    });
}

/// Every reading of the body of `who` while it is down in its seat: each must be a number,
/// and the capsule must meet something and be no larger than a body. What the readings were.
fn readings(sim: &Sim, who: EntityId) -> Vec<f64> {
    let e = sim.world().entity(who).unwrap();
    let place = sim.body_place(who).expect("a body");
    let character = e.character().unwrap();
    let posture = sim.posture(who).copied().unwrap_or_default();
    let (a, b, radius) = posture.body_capsule(e.position, e.rotation_y_deg, character, place);
    let eye = sim.eye(who).unwrap();
    let chest = sim.aim_point(e);
    let seated = sim.seated_body(who);
    let mut all = vec![
        a[0], a[1], a[2], b[0], b[1], b[2], radius, eye[0], eye[1], eye[2], chest[0], chest[1],
        chest[2],
    ];
    if let Some(seated) = seated {
        all.extend(seated.eye);
        all.extend(seated.chest);
    }
    assert!(
        all.iter().all(|v| v.is_finite()),
        "a reading is no number: {all:?}"
    );
    assert!(
        radius > 0.0 && radius <= character.radius_m,
        "the radius {radius}"
    );
    let length = between(a, b);
    assert!(
        length > 0.0 && length <= gamecraft_sim::SEATED_CAPSULE_MAX_HEIGHTS * character.height_m,
        "the capsule's length {length}: a seat's nonsense eye makes no capsule of the world"
    );
    // Nothing of the capsule is further from the seat's base than the capsule's own reach.
    let far = [a, b]
        .iter()
        .fold(0.0f64, |far, p| far.max(between(*p, e.position)));
    assert!(
        far <= gamecraft_sim::SEATED_CAPSULE_MAX_HEIGHTS * character.height_m + character.radius_m,
        "the capsule reaches {far} from the seat"
    );
    all
}

/// The distance between two points, metres.
fn between(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dy, dz) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// The panic hunt of a body in a seat, in world form: a seat whose `eye` is nonsense (at the
/// world's edge, under its own base), a vehicle on its roof or on its nose with a body down
/// in a seat, and a seat whose vehicle is removed while a body is down in it. Nothing panics,
/// every reading stays a number, and the body is met nowhere far from its seat.
#[test]
fn a_seat_with_nonsense_numbers_a_vehicle_on_its_roof_and_a_vehicle_removed_hurt_nothing() {
    // A NaN is refused by the document's own validation before a simulation is made.
    {
        let mut world = plain();
        let car = car(&mut world);
        let vehicle = world.entity_mut(car).unwrap();
        let seat = &mut vehicle.vehicle_mut().unwrap().seats[0];
        seat.cushion = None;
        seat.eye = Some([f64::NAN, 0.0, 0.0]);
        assert!(world.validate().is_err(), "a NaN eye is refused");
    }
    // A seat whose eye is at the world's edge: its body is still a body at the seat.
    for eye in [
        [1.0e6, 1.0e6, -1.0e6],
        [0.0, -50.0, 0.0],
        [1.0e6, -1.0e6, 0.5],
    ] {
        let (mut sim, driver, gun) = tilted(eye, None);
        down_by_a_command(&mut sim, driver);
        let _ = readings(&sim, driver);
        let hits = shot(&mut sim, gun, 270.0);
        for (who, point) in &hits {
            assert!(
                point.iter().all(|v| v.is_finite()),
                "eye {eye:?}: a hit at {point:?}"
            );
            let _ = who;
        }
    }
    // On its roof and on its nose, a body down in its seat slumps along the vehicle's own up:
    // the capsule stays over the seat and the readings are numbers.
    for (pitch, roll) in [(0.0, 180.0), (90.0, 0.0), (10.0, 170.0)] {
        let (mut sim, driver, _) = tilted([0.0, 1.2, -0.2], Some((pitch, roll)));
        down_by_a_command(&mut sim, driver);
        assert!(sim.seated(driver).is_some(), "still in its seat");
        let _ = readings(&sim, driver);
        sim.step(30);
        let _ = readings(&sim, driver);
    }
    // The vehicle removed while the body is down in it: the body is on foot where it stood,
    // as one down, and every reading is a number.
    let (mut sim, car, driver, _, _) = scene(&|_| Guns::new(), None, true);
    down_by_a_command(&mut sim, driver);
    let mut world = sim.world().clone();
    world.remove_entity(car).expect("the car is removed");
    sim.replace_world(world).unwrap();
    for _ in 0..5 {
        sim.step(1);
        assert!(sim.seated(driver).is_none(), "no seat left");
        let _ = readings(&sim, driver);
    }
}

/// A body down in a seat never falls (`collapse.rs`: one seated in a vehicle falls once it is
/// out of the seat), though its character has the `collapse` block: the slump is the picture,
/// never the box of a fall beside the car. Down and dead, down and alive, and after a minute.
#[test]
fn a_body_that_goes_down_in_its_seat_never_falls() {
    for alive in [false, true] {
        let (mut sim, _, driver, _, _) = scene(&|_| Guns::new(), None, alive);
        let mut world = sim.world().clone();
        world
            .entity_mut(driver)
            .unwrap()
            .character_mut()
            .unwrap()
            .collapse = Some(gamecraft_world::collapse::Collapse::default());
        sim.replace_world(world).unwrap();
        down_by_a_command(&mut sim, driver);
        assert!(
            sim.world().entity(driver).unwrap().is_down(),
            "down in its seat"
        );
        assert!(sim.seated(driver).is_some(), "still in its seat");
        assert!(
            sim.fallen(driver).is_none(),
            "alive {alive}: no fall in a seat"
        );
        sim.step(60);
        assert!(
            sim.fallen(driver).is_none(),
            "alive {alive}: no fall in a seat after a minute"
        );
        assert!(sim.all_fallen().is_empty());
    }
}
