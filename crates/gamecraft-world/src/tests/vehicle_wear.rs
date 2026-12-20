//! The wear of a vehicle's zones as data (`docs/design/physics.md`, *Vehicle damage*): the
//! curve of an engine's torque, a tyre's puncture and what a kept run leaves of a zone are
//! read with their defaults and written only when given; a number out of its range, and a
//! field where it does not belong, are refused by name; and the curve gives what it says,
//! between its points, below the first and at a whole zone.

use crate::limits::{TYRE_PRESSURE_MAX_KPA, ZONE_TORQUE_POINTS_MAX};
use crate::{
    Body, Component, EntityDraft, Shape, TorqueAtHealth, Vehicle, VehicleZone, Wheel, World,
    WorldError,
};

fn shape() -> Component {
    Component::Shape(Shape::default())
}

/// The car of four wheels, each with a tyre of the default pressure.
fn car() -> Vehicle {
    let wheel = |x: f64, z: f64| Wheel {
        wheel_mass_kg: Some(35.0),
        ..Wheel::at([x, 0.0, z])
    };
    Vehicle::on(vec![
        wheel(-0.8, -1.3),
        wheel(0.8, -1.3),
        wheel(-0.8, 1.3),
        wheel(0.8, 1.3),
    ])
}

fn world_with(vehicle: Vehicle) -> Result<World, WorldError> {
    let mut w = World::new("w", 1);
    w.add_entity(EntityDraft {
        name: "Car".into(),
        position: [0.0, 0.66, 0.0],
        components: vec![
            shape(),
            Component::Body(Body::default()),
            Component::Vehicle(vehicle),
        ],
        ..EntityDraft::default()
    })?;
    Ok(w)
}

/// The refusal of a world whose car `vehicle` makes, as the entity is added or once
/// validated; empty when the world is accepted.
fn refused(vehicle: Vehicle) -> String {
    match world_with(vehicle) {
        Err(e) => e.to_string(),
        Ok(w) => w
            .validate()
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default(),
    }
}

/// The refusal of the world whose car carries `zones` beside its wheels.
fn refused_zones(zones: Vec<VehicleZone>) -> String {
    let mut vehicle = car();
    vehicle.zones = zones;
    refused(vehicle)
}

fn engine() -> VehicleZone {
    VehicleZone::boxed("engine", [0.0, 0.5, -1.6], [1.4, 0.6, 1.0]).with_part("engine")
}

fn tyre(index: usize) -> VehicleZone {
    VehicleZone::of_wheel(
        ["front_left", "front_right", "rear_left", "rear_right"][index],
        index,
    )
}

fn tank() -> VehicleZone {
    VehicleZone {
        capacity_l: Some(95.0),
        ..VehicleZone::boxed("tank", [-0.5, 0.5, 1.4], [0.8, 0.6, 0.8]).with_part("fuel")
    }
}

fn curve(points: &[[f64; 2]]) -> TorqueAtHealth {
    TorqueAtHealth(points.to_vec())
}

#[test]
fn the_wear_of_a_zone_is_written_only_when_given_and_reads_back() {
    // A zone written before these fields existed is the same text, and reads the same.
    let plain = engine();
    let text = serde_json::to_string(&plain).unwrap();
    assert_eq!(
        text,
        r#"{"name":"engine","box":{"at":[0.0,0.5,-1.6],"size":[1.4,0.6,1.0]},"part":"engine"}"#
    );
    assert_eq!(serde_json::from_str::<VehicleZone>(&text).unwrap(), plain);
    assert!(plain.health_left() == 100.0);
    assert!(plain.health_share() == 1.0 && !plain.punctures());
    assert_eq!(
        plain.torque_at(0.3),
        1.0,
        "no curve: the whole torque until no health"
    );
    assert_eq!(plain.torque_share(), 1.0);

    // Each field given, in the order of the zone, and read back the same: what the simulation
    // kept is the number the document has, so a kept world reads back as it was left.
    let worn = VehicleZone {
        torque_at_health: Some(curve(&[[0.0, 0.0], [0.5, 0.6]])),
        health: 800.0,
        health_now: Some(480.0),
        ..engine()
    };
    let text = serde_json::to_string(&worn).unwrap();
    assert_eq!(
        text,
        r#"{"name":"engine","box":{"at":[0.0,0.5,-1.6],"size":[1.4,0.6,1.0]},"part":"engine","health":800.0,"torque_at_health":[[0.0,0.0],[0.5,0.6]],"health_now":480.0}"#
    );
    let back = serde_json::from_str::<VehicleZone>(&text).unwrap();
    assert_eq!(back, worn);
    // The points of the curve in any order: read by rising health, as a document writes them.
    let given = r#"{"name":"engine","part":"engine","torque_at_health":[[0.5,0.6],[0.0,0.0]]}"#;
    let sorted = serde_json::from_str::<VehicleZone>(given).unwrap();
    assert_eq!(
        serde_json::to_string(&sorted).unwrap(),
        r#"{"name":"engine","part":"engine","torque_at_health":[[0.0,0.0],[0.5,0.6]]}"#
    );
    // A quarter of its health, between the two points: half of what the curve gives at half.
    let mut quarter = sorted.clone();
    quarter.health_now = Some(25.0);
    assert!(
        (quarter.torque_share() - 0.3).abs() < 1e-12,
        "{}",
        quarter.torque_share()
    );
    assert_eq!(back.health_left().to_bits(), 480.0f64.to_bits());
    assert!(
        (worn.torque_share() - 0.68).abs() < 1e-12,
        "{}",
        worn.torque_share()
    );

    // A punctured tyre with the air it has lost, and a tank with what is left in it.
    let flat = VehicleZone {
        leak_kpa_per_s: Some(20.0),
        puncture_below: Some(0.8),
        health_now: Some(60.0),
        tyre_pressure_kpa: Some(150.5),
        ..tyre(0)
    };
    let text = serde_json::to_string(&flat).unwrap();
    assert_eq!(
        text,
        r#"{"name":"front_left","wheel":0,"puncture_below":0.8,"leak_kpa_per_s":20.0,"health_now":60.0,"tyre_pressure_kpa":150.5}"#
    );
    let back = serde_json::from_str::<VehicleZone>(&text).unwrap();
    assert_eq!(back, flat);
    assert!(flat.punctures() && flat.puncture_below_or_default() == 0.8);
    assert!((flat.health_share() - 0.6).abs() < 1e-12);
    let half = VehicleZone {
        fuel_l: Some(47.5),
        health_now: Some(0.0),
        ..tank()
    };
    let text = serde_json::to_string(&half).unwrap();
    assert_eq!(
        text,
        r#"{"name":"tank","box":{"at":[-0.5,0.5,1.4],"size":[0.8,0.6,0.8]},"part":"fuel","capacity_l":95.0,"health_now":0.0,"fuel_l":47.5}"#
    );
    assert_eq!(serde_json::from_str::<VehicleZone>(&text).unwrap(), half);
    assert_eq!(half.health_left(), 0.0);

    // A threshold left out is any loss of health.
    let any = VehicleZone {
        leak_kpa_per_s: Some(5.0),
        ..tyre(1)
    };
    assert_eq!(any.puncture_below_or_default(), 1.0);
    assert_eq!(
        serde_json::to_string(&any).unwrap(),
        r#"{"name":"front_right","wheel":1,"leak_kpa_per_s":5.0}"#
    );
    // A health now that is not a number, made in code: the zone is whole, never below 0.
    let odd = VehicleZone {
        health_now: Some(f64::NAN),
        ..tyre(2)
    };
    assert_eq!(odd.health_left(), 100.0);
    let odd = VehicleZone {
        health_now: Some(-5.0),
        ..tyre(2)
    };
    assert_eq!(odd.health_left(), 0.0);
    assert_eq!(odd.health_share(), 0.0);
}

#[test]
fn the_curve_gives_what_it_says_between_its_points_below_the_first_and_at_a_whole_zone() {
    // 60 % at half the health, none just above no health.
    let worn = curve(&[[0.5, 0.6], [0.0, 0.0]]);
    assert_eq!(worn.at(1.0), 1.0, "a whole zone gives the whole torque");
    assert!((worn.at(0.75) - 0.8).abs() < 1e-12);
    assert_eq!(worn.at(0.5), 0.6);
    assert!((worn.at(0.25) - 0.3).abs() < 1e-12);
    assert_eq!(worn.at(0.0), 0.0, "no health: nothing");
    assert_eq!(worn.at(-1.0), 0.0);
    assert_eq!(worn.at(f64::NAN), 0.0, "a number that is not one: nothing");
    assert_eq!(worn.at(2.0), 1.0);
    // One point: linear to the whole zone above it, what it gives below it.
    let one = curve(&[[0.5, 0.6]]);
    assert!((one.at(0.75) - 0.8).abs() < 1e-12);
    assert_eq!(one.at(0.25), 0.6, "below the first point: what it gives");
    assert_eq!(one.at(0.0), 0.0);
    // Three points, the last the whole zone said in so many words.
    let three = curve(&[[0.2, 0.0], [0.6, 0.5], [1.0, 1.0]]);
    assert!((three.at(0.4) - 0.25).abs() < 1e-12);
    assert!((three.at(0.8) - 0.75).abs() < 1e-12);
    assert_eq!(
        three.at(0.1),
        0.0,
        "below the first point, just above no health"
    );
    // A curve no document could hold, made in code: the answer is still a number.
    let wild = TorqueAtHealth(vec![[f64::NAN, 0.5], [0.5, 0.6], [0.25, 0.9], [1.5, 0.1]]);
    let at = wild.at(0.4);
    assert!((at - 0.72).abs() < 1e-12, "{at}");
    assert_eq!(wild.at(0.1), 0.9);
    assert_eq!(curve(&[]).at(0.5), 1.0);
    assert_eq!(TorqueAtHealth(vec![[2.0, 0.5]]).at(0.5), 1.0);
}

#[test]
fn a_torque_curve_is_shares_rising_with_the_health_of_an_engine_zone() {
    // Each fault names the field, the point and what is wanted.
    let with = |points: &[[f64; 2]]| {
        refused_zones(vec![VehicleZone {
            torque_at_health: Some(curve(points)),
            ..engine()
        }])
    };
    assert_eq!(
        with(&[[0.5, 0.6], [0.0, 0.0]]),
        "",
        "a good curve is accepted"
    );
    let good = serde_json::to_string(&VehicleZone {
        torque_at_health: Some(curve(&[[0.5, 0.6], [0.0, 0.0]])),
        ..engine()
    })
    .unwrap();
    assert!(good.contains(r#""torque_at_health":[[0.5,0.6],[0.0,0.0]]"#));

    let text = with(&[]);
    assert!(
        text.contains("vehicle.zones[0].torque_at_health is 0 points; it needs 1 to")
            && text.contains(&ZONE_TORQUE_POINTS_MAX.to_string()),
        "{text}"
    );
    let too_many: Vec<[f64; 2]> = (0..=ZONE_TORQUE_POINTS_MAX)
        .map(|i| [i as f64 / (ZONE_TORQUE_POINTS_MAX + 1) as f64, 0.5])
        .collect();
    let text = with(&too_many);
    assert!(text.contains("is 17 points; it needs 1 to 16"), "{text}");

    let text = with(&[[-0.1, 0.5]]);
    assert!(
        text.contains("vehicle.zones[0].torque_at_health[0] is -0.1; it must be a finite number from 0 to 1 as the first of [health, torque]"),
        "{text}"
    );
    let text = with(&[[0.5, 1.5]]);
    assert!(
        text.contains("torque_at_health[0] is 1.5; it must be a finite number from 0 to 1 as the second of [health, torque]"),
        "{text}"
    );
    let text = with(&[[0.5, f64::NAN]]);
    assert!(
        text.contains("torque_at_health[0] is NaN; it must be a finite number"),
        "{text}"
    );
    let text = with(&[[0.5, 0.6], [0.5, 0.7]]);
    assert!(
        text.contains("torque_at_health[1] is [0.5, 0.7]; its health must be above the 0.5 of the point before"),
        "{text}"
    );
    assert_eq!(
        with(&[[0.75, 0.7], [0.5, 0.6], [1.0, 1.0]]),
        "",
        "any order of the points is read by rising health"
    );
    let text = with(&[[0.75, 0.7], [0.5, 0.6], [0.5, 0.9], [1.0, 1.0]]);
    assert!(text.contains("torque_at_health[2] is [0.5, 0.9]; its health must be above the 0.5 of the point before"), "{text}");
    let text = with(&[[1.0, 0.9]]);
    assert!(
        text.contains("torque_at_health[0] is [1, 0.9]; a whole zone gives the whole torque: give [1, 1], or leave the point out"),
        "{text}"
    );
    // The curve is an engine's: a zone that is no engine is refused the field.
    let text = refused_zones(vec![VehicleZone {
        torque_at_health: Some(curve(&[[0.5, 0.6]])),
        ..VehicleZone::boxed("gearbox", [0.0, 0.4, 0.0], [1.0, 0.5, 1.0])
    }]);
    assert!(
        text.contains("vehicle.zones[0].torque_at_health is set; only the torque of an engine falls with its health"),
        "{text}"
    );
    let text = refused_zones(vec![VehicleZone {
        torque_at_health: Some(curve(&[[0.5, 0.6]])),
        ..tyre(2)
    }]);
    assert!(
        text.contains("only the torque of an engine falls with its health"),
        "{text}"
    );
}

#[test]
fn a_puncture_is_a_wheel_s_tyre_with_a_tyre_that_leaks_at_its_rate() {
    let with = |zone: VehicleZone| refused_zones(vec![zone]);
    let leaking = VehicleZone {
        leak_kpa_per_s: Some(20.0),
        ..tyre(0)
    };
    assert_eq!(with(leaking.clone()), "");
    let text = with(VehicleZone {
        leak_kpa_per_s: Some(0.0),
        ..tyre(0)
    });
    assert!(
        text.contains("vehicle.zones[0].leak_kpa_per_s is 0; it must be above 0: a tyre that loses no air does not puncture"),
        "{text}"
    );
    let text = with(VehicleZone {
        leak_kpa_per_s: Some(TYRE_PRESSURE_MAX_KPA + 1.0),
        ..tyre(0)
    });
    assert!(
        text.contains(&format!(
            "vehicle.zones[0].leak_kpa_per_s is 1501; it must be a finite number from 0 to {TYRE_PRESSURE_MAX_KPA} kilopascals per second"
        )),
        "{text}"
    );
    let text = with(VehicleZone {
        leak_kpa_per_s: Some(f64::NAN),
        ..tyre(0)
    });
    assert!(
        text.contains("vehicle.zones[0].leak_kpa_per_s is NaN; it must be a finite number"),
        "{text}"
    );

    // Only a wheel's tyre, and one that has a tyre.
    let text = with(VehicleZone {
        leak_kpa_per_s: Some(20.0),
        ..engine()
    });
    assert!(
        text.contains(
            "vehicle.zones[0].leak_kpa_per_s is 20; only a wheel's tyre holds air: give `wheel`"
        ),
        "{text}"
    );
    let mut bare = car();
    for wheel in &mut bare.wheels {
        wheel.wheel_mass_kg = None;
    }
    bare.zones = vec![leaking];
    let text = refused(bare);
    assert!(
        text.contains("vehicle.zones[0].leak_kpa_per_s is 20; that wheel has no tyre to lose air"),
        "{text}"
    );

    // A threshold says below what health the leak of `leak_kpa_per_s` starts.
    let text = with(VehicleZone {
        puncture_below: Some(0.5),
        ..tyre(0)
    });
    assert!(
        text.contains("vehicle.zones[0].puncture_below is 0.5; it says below what health the tyre loses the air that `leak_kpa_per_s` names"),
        "{text}"
    );
    let text = with(VehicleZone {
        puncture_below: Some(1.5),
        leak_kpa_per_s: Some(20.0),
        ..tyre(0)
    });
    assert!(
        text.contains("vehicle.zones[0].puncture_below is 1.5; it must be a finite number from 0 to 1 as a share of the zone's whole health"),
        "{text}"
    );
}

#[test]
fn what_a_kept_run_leaves_of_a_zone_is_checked() {
    let with = |zone: VehicleZone| refused_zones(vec![zone]);
    let now = |health_now: f64| VehicleZone {
        health_now: Some(health_now),
        ..engine()
    };
    assert_eq!(
        with(now(0.0)),
        "",
        "a zone at no health is disabled, not invalid"
    );
    assert_eq!(with(now(100.0)), "");
    let text = with(now(-1.0));
    assert!(
        text.contains("vehicle.zones[0].health_now is -1; it must be a finite number from 0 to the zone's health of 100"),
        "{text}"
    );
    let text = with(VehicleZone {
        health: 800.0,
        ..now(800.5)
    });
    assert!(
        text.contains(
            "health_now is 800.5; it must be a finite number from 0 to the zone's health of 800"
        ),
        "{text}"
    );
    let text = with(now(f64::NAN));
    assert!(
        text.contains("vehicle.zones[0].health_now is NaN; it must be a finite number"),
        "{text}"
    );

    let text = with(VehicleZone {
        fuel_l: Some(47.5),
        ..tank()
    });
    assert_eq!(text, "");
    let text = with(VehicleZone {
        fuel_l: Some(96.0),
        ..tank()
    });
    assert!(
        text.contains("vehicle.zones[0].fuel_l is 96; it must be a finite number from 0 to the tank's `capacity_l` of 95 litres"),
        "{text}"
    );
    let text = with(VehicleZone {
        fuel_l: Some(1.0),
        ..engine()
    });
    assert!(
        text.contains(
            "fuel_l is 1; it must be a finite number from 0 to the tank's `capacity_l` of 0 litres"
        ),
        "{text}"
    );
    let text = with(VehicleZone {
        fuel_l: Some(1.0),
        ..VehicleZone::boxed("tank", [-0.5, 0.5, 1.4], [0.8, 0.6, 0.8]).with_part("fuel")
    });
    assert!(
        text.contains("only the tank of a fuel zone holds fuel"),
        "{text}"
    );

    let text = with(VehicleZone {
        tyre_pressure_kpa: Some(150.0),
        ..tyre(0)
    });
    assert!(
        text.contains("vehicle.zones[0].tyre_pressure_kpa is 150; only a tyre that can puncture has a pressure of its own"),
        "{text}"
    );
    let text = with(VehicleZone {
        tyre_pressure_kpa: Some(1501.0),
        leak_kpa_per_s: Some(20.0),
        ..tyre(0)
    });
    assert!(
        text.contains("vehicle.zones[0].tyre_pressure_kpa is 1501; it must be a finite number from 0 to 1500 kilopascals"),
        "{text}"
    );
}
