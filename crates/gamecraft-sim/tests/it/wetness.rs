//! The wetness of the ground (`docs/design/vehicle-dynamics.md`, *Step 2*: a wet surface that
//! dries): it rises while it rains and falls after the rain stops, in closed form; a world
//! loads as wet as it rains unless the document says otherwise, so steady rain drives as it
//! always did; a car stops longer right after the rain than on dry ground and as on dry
//! ground once the ground has dried; a change of rain while the world plays is followed over
//! time; the state hash covers the wetness only where it differs from the rain; a kept run
//! writes it only then.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use gamecraft_sim::{Sim, TICK_HZ, VehicleInput};
use gamecraft_world::{
    Body, Component, DEFAULT_DRYING_RATE_PER_S, DEFAULT_WETTING_RATE_PER_S, EntityDraft, EntityId,
    Material, Shape, ShapeKind, Vehicle, Wheel,
};

const MASS_KG: f64 = 1200.0;
const REST_M: f64 = 0.3;
const RADIUS_M: f64 = 0.35;
const WHEELBASE_M: f64 = 2.6;
/// Brakes that lock the wheels of this car: the stop is the tyres' slide alone.
const LOCKING_BRAKE_N: f64 = 40_000.0;

/// The ticks of `seconds`.
fn ticks(seconds: u32) -> u32 {
    seconds * TICK_HZ
}

/// A flat world whose ground is asphalt, at `rain`, saying `wetness` of the ground when it
/// is `Some`.
fn asphalt(rain: f64, wetness: Option<f64>) -> gamecraft_world::World {
    let mut world = common::flat_world(0.0);
    if let Some(terrain) = world.terrain.as_mut() {
        terrain.material = Some("asphalt".to_owned());
    }
    world.materials.insert(
        "asphalt".to_owned(),
        Material {
            resistance_mpa: 5.0,
            hard: false,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: None,
            spall: None,
            wear: None,
            effect: None,
        },
    );
    world.environment.rain = rain;
    world.environment.wetness = wetness;
    world
}

/// A flat world at `rain` with a character on it, saying `wetness` when it is `Some`.
fn with_a_character(rain: f64, wetness: Option<f64>) -> gamecraft_world::World {
    let mut world = common::flat_world(0.0);
    world.environment.rain = rain;
    world.environment.wetness = wetness;
    // The rain wets the ground here; it does not pond: the water layer's own rain is all but
    // turned off, so two worlds alike but for their wetness are the same world once soaked
    // (since 2026-12-20 the rain also fills the layer's cells and the ground's store, which a
    // world already wet and one soaked by this rain keep differently: `runoff.rs` has the
    // layer's hash).
    world.runoff = Some(gamecraft_world::Runoff {
        rain_m_per_s: Some(1.0e-12),
        ..gamecraft_world::Runoff::default()
    });
    common::add_character(&mut world, [0.0, 0.0, 0.0]);
    world
}

/// The car of `tyre_grip.rs`, as an entity: the box with a body of `MASS_KG` and a vehicle
/// whose steering wheels are in front and whose driven wheels are behind.
fn car(world: &mut gamecraft_world::World, brake_force_n: f64) -> EntityId {
    let front = |x: f64| Wheel {
        steer: true,
        tyre_pressure_kpa: Some(220.0),
        ..Wheel::at([x, 0.0, -WHEELBASE_M / 2.0])
    };
    let rear = |x: f64| Wheel {
        drive: true,
        tyre_pressure_kpa: Some(220.0),
        ..Wheel::at([x, 0.0, WHEELBASE_M / 2.0])
    };
    world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, REST_M + RADIUS_M, 100.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [1.8, 0.6, 4.0],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(MASS_KG)),
                Component::Vehicle(Vehicle {
                    brake_force_n,
                    ..Vehicle::on(vec![front(-0.8), front(0.8), rear(-0.8), rear(0.8)])
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The wetness the closed form gives after `seconds` of a rain of `rain` from `start`, at
/// the engine's rates: towards the rain in a straight line, never past it.
fn closed_form(start: f64, rain: f64, seconds: u32) -> f64 {
    if start < rain {
        (start + f64::from(seconds) * DEFAULT_WETTING_RATE_PER_S).min(rain)
    } else {
        (start - f64::from(seconds) * DEFAULT_DRYING_RATE_PER_S).max(rain)
    }
}

#[test]
fn the_ground_wets_in_a_minute_and_dries_in_ten_while_the_world_plays() {
    // A document says the ground is dry though it rains (a shower that has just begun): a
    // sixtieth wetter every second, the rain itself within a minute; nothing is kept from
    // then on.
    let mut sim = Sim::new(asphalt(1.0, Some(0.0))).unwrap();
    assert_eq!(sim.wetness(), 0.0);
    assert_eq!(sim.wetness_apart_from_rain(), Some(0.0));
    assert_eq!(
        sim.world().environment.ground_wetness(),
        sim.wetness(),
        "the running world says what the simulation reads"
    );
    for seconds in 1..=59u32 {
        sim.step(ticks(1));
        let wet = sim.wetness();
        assert!(
            (wet - closed_form(0.0, 1.0, seconds)).abs() < 1e-9,
            "second {seconds}: {wet}"
        );
    }
    sim.step(ticks(3));
    assert_eq!(sim.wetness(), 1.0);
    assert_eq!(sim.wetness_apart_from_rain(), None, "as wet as it rains");
    assert_eq!(sim.world().environment.wetness, None);
    // The rain stops (the world taken over with another rain): a 600th drier every second,
    // dry in ten minutes, and kept, in the hash, until then.
    let mut stopped = sim.world().clone();
    stopped.environment.rain = 0.0;
    sim.replace_world(stopped).unwrap();
    assert_eq!(
        sim.wetness(),
        1.0,
        "a change of rain does not dry the ground"
    );
    for seconds in 1..=599u32 {
        sim.step(ticks(1));
        let wet = sim.wetness();
        assert!(
            (wet - closed_form(1.0, 0.0, seconds)).abs() < 1e-9,
            "second {seconds}: {wet}"
        );
        assert!(sim.wetness_apart_from_rain().is_some());
    }
    sim.step(ticks(3));
    assert_eq!(sim.wetness(), 0.0);
    assert_eq!(sim.wetness_apart_from_rain(), None, "dry: nothing is kept");
    // The rain comes back at half: wet to half in thirty seconds, and holds there.
    let mut half = sim.world().clone();
    half.environment.rain = 0.5;
    sim.replace_world(half).unwrap();
    sim.step(ticks(29));
    assert!(
        (sim.wetness() - 29.0 / 60.0).abs() < 1e-9,
        "{}",
        sim.wetness()
    );
    sim.step(ticks(3));
    assert_eq!(sim.wetness(), 0.5);
    assert_eq!(sim.wetness_apart_from_rain(), None);
}

#[test]
fn a_world_loads_as_wet_as_it_rains_and_steady_rain_keeps_its_hash() {
    // Nothing said: as wet as it rains from the first tick, for as long as the rain is
    // steady, so nothing is in the hash: a world that says the rain's own value, and one
    // that says nothing, are the same run to the bit, and a dry world is too.
    for rain in [0.0, 0.4, 1.0] {
        let plain = Sim::new(with_a_character(rain, None)).unwrap();
        let said = Sim::new(with_a_character(rain, Some(rain))).unwrap();
        assert_eq!(
            plain.wetness_apart_from_rain(),
            None,
            "rain {rain}: nothing kept"
        );
        assert_eq!(plain.state_hash(), said.state_hash(), "rain {rain}, tick 0");
        let (mut plain, mut said) = (plain, said);
        for _ in 0..5 {
            plain.step(600);
            said.step(600);
            assert_eq!(plain.wetness(), rain);
            assert_eq!(plain.wetness_apart_from_rain(), None);
            assert_eq!(plain.state_hash(), said.state_hash(), "rain {rain}");
        }
    }
}

#[test]
fn the_state_hash_covers_the_wetness_only_where_it_differs_from_the_rain() {
    // Two worlds alike but for the ground: one dry under rain, one as wet as it rains. They
    // agree on the tick before the rain is heavier than the ground (here: never, so the one
    // that says the rain's value agrees throughout), and part from the first tick on which
    // the ground is not as wet as the rain; the hashes follow the wetness while it differs,
    // and agree again once the ground is as wet as it rains.
    let plain = || with_a_character(1.0, None);
    let dry = || with_a_character(1.0, Some(0.0));
    let (mut a, mut b) = (Sim::new(plain()).unwrap(), Sim::new(dry()).unwrap());
    assert_ne!(a.state_hash(), b.state_hash(), "tick 0: the ground differs");
    // The same two histories give the same hashes: two runs agree, to the bit.
    let (mut c, mut d) = (Sim::new(plain()).unwrap(), Sim::new(dry()).unwrap());
    let mut tick = 0u32;
    // Soaked within the minute, to within the rounding of the many additions.
    while b.wetness_apart_from_rain().is_some() && tick < 3660 {
        a.step(1);
        b.step(1);
        tick += 1;
        if tick.is_multiple_of(600) {
            c.step(600);
            d.step(600);
            assert_eq!((a.tick(), a.state_hash()), (c.tick(), c.state_hash()));
            assert_eq!((b.tick(), b.state_hash()), (d.tick(), d.state_hash()));
        }
    }
    assert!((3599..3660).contains(&tick), "soaked at tick {tick}");
    assert_eq!(b.wetness(), 1.0);
    assert_eq!(b.wetness_apart_from_rain(), None);
    // Soaked, the two worlds are the same world: the same hash from the next tick on (the
    // ticks before differ in the hash only through the wetness they no longer hold).
    a.step(1);
    b.step(1);
    assert_eq!(a.state_hash(), b.state_hash());
    // A world that differs in its wetness from the rain differs in its hash from itself
    // with the rain's value.
    let wet = Sim::new(with_a_character(0.5, Some(0.2))).unwrap();
    let steady = Sim::new(with_a_character(0.5, None)).unwrap();
    assert_ne!(wet.state_hash(), steady.state_hash());
}

#[test]
fn a_kept_run_writes_the_wetness_only_while_it_differs_from_the_rain() {
    // A drying ground is kept in the document a session keeps; a ground as wet as it rains
    // (or dry under no rain) writes nothing, as before the ground could dry.
    let mut sim = Sim::new(asphalt(0.0, Some(1.0))).unwrap();
    sim.step(ticks(1));
    let kept = sim.world().clone();
    assert!(
        kept.environment
            .wetness
            .is_some_and(|w| (w - (1.0 - 1.0 / 600.0)).abs() < 1e-9),
        "{:?}",
        kept.environment.wetness
    );
    assert!(
        kept.to_json_unchecked().unwrap().contains("\"wetness\""),
        "kept in the document"
    );
    sim.step(ticks(700));
    assert_eq!(sim.world().environment.wetness, None);
    let text = sim.world().to_json_unchecked().unwrap();
    assert!(!text.contains("wetness"), "{text}");
}

#[test]
fn a_car_stops_longer_right_after_the_rain_than_on_dry_ground_and_as_on_dry_once_dried() {
    // The car of `tyre_grip.rs` on asphalt at 5 m/s, stopped on brakes that lock: on dry
    // ground it slides `v^2 m / (2 F)`; under steady rain 1.43 times further at 0.7 of its
    // grip. The rain stops: right after, the ground is still soaked and the stop is the wet
    // one; ten minutes later the ground is dry, every wheel reads full grip again and the
    // stop is the dry one.
    fn stop_after(rain_stops_seconds_before: u32) -> (f64, f64) {
        let mut world = asphalt(1.0, None);
        let car = car(&mut world, LOCKING_BRAKE_N);
        let mut sim = Sim::new(world).unwrap();
        sim.step(1);
        assert_eq!(sim.vehicle(car).unwrap().wheels[0].grip, 0.7);
        // The rain stops; the car stands while the ground dries for as long as said, at most
        // the ten minutes the default takes.
        let mut stopped = sim.world().clone();
        stopped.environment.rain = 0.0;
        sim.replace_world(stopped).unwrap();
        sim.step(ticks(rain_stops_seconds_before.min(600)));
        if rain_stops_seconds_before >= 600 {
            // Dry within a tick or two of the ten minutes: the rounding of 36 000 small steps.
            let mut more = 0;
            while sim.wetness_apart_from_rain().is_some() && more < 600 {
                sim.step(1);
                more += 1;
            }
            assert!(more < 600, "the ground is still {:?}", sim.wetness());
        }
        let grip = sim.vehicle(car).unwrap().wheels[0].grip;
        // Launched to 5 m/s, its wheels rolling, then stopped on the locked brakes.
        sim.impulse_body(car, [0.0, 0.0, -MASS_KG * 5.0], [0.0; 3], None)
            .unwrap();
        sim.step(90);
        let start = common::pos(&sim, car);
        sim.set_vehicle_input(
            car,
            VehicleInput {
                brake: 1.0,
                ..VehicleInput::ZERO
            },
        )
        .unwrap();
        let mut ticks_braking = 0;
        while sim.vehicle(car).unwrap().speed_mps > 0.3 && ticks_braking < 6000 {
            sim.step(1);
            ticks_braking += 1;
        }
        let stop = common::pos(&sim, car);
        ((start[2] - stop[2]).abs(), grip)
    }
    let (dry, dry_grip) = stop_after(600);
    let (soaked, soaked_grip) = stop_after(0);
    assert!((dry_grip - 1.0).abs() < 1e-12, "{dry_grip}");
    assert!((soaked_grip - 0.7).abs() < 1e-12, "{soaked_grip}");
    assert!(
        soaked / dry > 1.3 && soaked / dry < 1.6,
        "soaked {soaked} m against dry {dry} m: {} times",
        soaked / dry
    );
    // Half dry (five minutes): between the two.
    let (half, half_grip) = stop_after(300);
    // A tick's drying behind: the wheels read the ground as the tick before left it.
    assert!((half_grip - 0.85).abs() < 1e-4, "{half_grip}");
    assert!(
        half < soaked && half > dry,
        "{half} between {soaked} and {dry}"
    );
}

#[test]
fn a_change_of_the_wetness_by_a_command_is_taken_at_once_and_the_rain_is_followed_in_time() {
    // A game master soaks or dries the ground at once (the world taken over says so), and a
    // change of the rain alone is followed at the rates: from dry, under rain, a sixth of
    // the way in ten seconds.
    let mut sim = Sim::new(with_a_character(0.0, None)).unwrap();
    sim.step(1);
    let mut raining = sim.world().clone();
    raining.environment.rain = 1.0;
    sim.replace_world(raining).unwrap();
    assert_eq!(
        sim.wetness(),
        0.0,
        "the rain's change does not wet the ground at once"
    );
    sim.step(ticks(10));
    assert!(
        (sim.wetness() - 10.0 / 60.0).abs() < 1e-9,
        "{}",
        sim.wetness()
    );
    let mut dried = sim.world().clone();
    dried.environment.wetness = Some(0.0);
    sim.replace_world(dried).unwrap();
    assert_eq!(sim.wetness(), 0.0);
    assert_eq!(sim.wetness_apart_from_rain(), Some(0.0));
    let mut soaked = sim.world().clone();
    soaked.environment.wetness = Some(1.0);
    sim.replace_world(soaked).unwrap();
    assert_eq!(sim.wetness(), 1.0);
    assert_eq!(sim.wetness_apart_from_rain(), None, "the rain's own value");
}

#[test]
fn a_rain_set_before_the_first_tick_is_the_weather_the_world_starts_in() {
    // No tick has passed: a change of the rain is the weather the world starts in, and the
    // ground is as wet as it rains at once, as if the document had said so; the run is the
    // same, to the bit, as one of a world that started under that rain.
    let mut set = Sim::new(with_a_character(0.0, None)).unwrap();
    let mut raining = set.world().clone();
    raining.environment.rain = 0.7;
    set.replace_world(raining).unwrap();
    assert_eq!(set.wetness(), 0.7);
    assert_eq!(set.wetness_apart_from_rain(), None, "nothing is kept");
    let mut started = Sim::new(with_a_character(0.7, None)).unwrap();
    assert_eq!(set.state_hash(), started.state_hash());
    for _ in 0..10 {
        set.step(60);
        started.step(60);
    }
    assert_eq!(set.state_hash(), started.state_hash());
    // After a tick it is a change while the world plays: followed from where the ground
    // stood.
    let mut followed = Sim::new(with_a_character(0.0, None)).unwrap();
    followed.step(1);
    let mut raining = followed.world().clone();
    raining.environment.rain = 0.7;
    followed.replace_world(raining).unwrap();
    assert_eq!(followed.wetness(), 0.0);
    assert_eq!(followed.wetness_apart_from_rain(), Some(0.0));
}

#[test]
fn a_world_s_own_rates_move_its_ground() {
    // Twice the wetting: soaked in thirty seconds, at the world's rate.
    let mut world = asphalt(1.0, Some(0.0));
    world.environment.wetting_rate_per_s = Some(2.0 / 60.0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(ticks(29));
    assert!(
        (sim.wetness() - 29.0 * 2.0 / 60.0).abs() < 1e-9,
        "{}",
        sim.wetness()
    );
    sim.step(ticks(2));
    assert_eq!(sim.wetness(), 1.0);
}
