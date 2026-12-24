//! The drivetrain and the brakes as data (`docs/design/vehicle-dynamics.md`, step 3): a
//! block left to its defaults reads back as it was written, its axles come from the driven
//! wheels, and every number out of its range is refused by name with the nearest valid
//! value.

use crate::EntityDraft;
use crate::limits::BRAKE_TORQUE_DEFAULT_NM;
use crate::{
    Brakes, Component, Differential, DifferentialKind, Drivetrain, Engine, Gearbox, GearboxMode,
    Shape, TORQUE_CURVE_DEFAULT, TorquePoint, Vehicle, Wheel, World,
};

fn shape() -> Component {
    Component::Shape(Shape::default())
}

/// The car of four wheels whose rear wheels drive.
fn car() -> Vehicle {
    let front = |x: f64| Wheel {
        steer: true,
        ..Wheel::at([x, 0.0, -1.3])
    };
    let rear = |x: f64| Wheel {
        drive: true,
        ..Wheel::at([x, 0.0, 1.3])
    };
    Vehicle::on(vec![front(-0.8), front(0.8), rear(-0.8), rear(0.8)])
}

fn world_with(vehicle: Vehicle) -> Result<World, crate::WorldError> {
    let mut w = World::new("w", 1);
    w.add_entity(EntityDraft {
        name: "Car".into(),
        position: [0.0, 0.66, 0.0],
        components: vec![
            shape(),
            Component::Body(crate::body::Body::default()),
            Component::Vehicle(vehicle),
        ],
        ..EntityDraft::default()
    })?;
    Ok(w)
}

/// The refusal of a world whose car `change` makes: as the entity is added, or once
/// validated.
fn refused(vehicle: Vehicle) -> String {
    let shown = format!("{:?}", vehicle.drivetrain);
    match world_with(vehicle) {
        Err(e) => e.to_string(),
        Ok(w) => match w.validate() {
            Ok(()) => panic!("the vehicle was accepted: {shown}"),
            Err(e) => e.to_string(),
        },
    }
}

#[test]
fn a_drivetrain_left_to_its_defaults_is_written_as_an_empty_block_and_reads_back() {
    let mut with = car();
    with.drivetrain = Some(Drivetrain::default());
    with.brakes = Some(Brakes::default());
    let text = serde_json::to_string(&Component::Vehicle(with.clone())).unwrap();
    assert!(text.ends_with(r#""drivetrain":{},"brakes":{}}"#), "{text}");
    assert_eq!(
        serde_json::from_str::<Component>(&text).unwrap(),
        Component::Vehicle(with)
    );
    // The defaults are a small car's.
    let engine = Engine::default();
    assert_eq!(engine.torque_curve, TORQUE_CURVE_DEFAULT.to_vec());
    assert_eq!(engine.idle_rpm_or_first(), 800.0);
    assert_eq!(engine.limiter_rpm_or_last(), 6500.0);
    assert!((engine.torque_at(1000.0) - 325.0 / 3.0).abs() < 1.0e-9);
    assert_eq!(engine.torque_at(3000.0), 130.0);
    assert_eq!(engine.torque_at(500.0), 105.0);
    assert_eq!(engine.torque_at(7000.0), 92.0);
    assert!((engine.torque_at(4500.0) - 124.0).abs() < 1.0e-9);
    let gearbox = Gearbox::default();
    assert_eq!(gearbox.ratios, vec![3.5, 2.0, 1.4, 1.0, 0.8]);
    assert_eq!(gearbox.reverse_or_first(), 3.5);
    assert_eq!(gearbox.final_drive_or_default(), 3.9);
    assert_eq!(gearbox.mode, GearboxMode::Automatic);
    assert_eq!(gearbox.shift_time_s_or_default(), 0.25);
    // The shift points fall where the idle and the limiter put them, 85 and 25 percent of
    // the way between them.
    let (idle, limiter) = (engine.idle_rpm_or_first(), engine.limiter_rpm_or_last());
    let up = gearbox.shift_up_rpm_or_default(idle, limiter);
    let down = gearbox.shift_down_rpm_or_default(idle, limiter);
    assert!((up - 5645.0).abs() < 1.0e-9, "{up}");
    assert!((down - 2225.0).abs() < 1.0e-9, "{down}");
    // Given, each is taken as given, and written.
    let mut given = Drivetrain {
        engine: Engine {
            idle_rpm: Some(900.0),
            inertia_kg_m2: Some(0.3),
            ..Engine::default()
        },
        gearbox: Gearbox {
            mode: GearboxMode::Manual,
            final_drive: Some(4.1),
            shift_time_s: Some(0.4),
            ..Gearbox::default()
        },
        axles: Some(vec![crate::Axle {
            wheels: vec![2, 3],
            differential: Differential {
                kind: DifferentialKind::Locked,
                ..Differential::default()
            },
        }]),
        transfer: None,
        ..Drivetrain::default()
    };
    given.clutch.torque_nm = Some(350.0);
    let text = serde_json::to_string(&given).unwrap();
    assert_eq!(
        text,
        r#"{"engine":{"idle_rpm":900.0,"inertia_kg_m2":0.3},"clutch":{"torque_nm":350.0},"gearbox":{"final_drive":4.1,"mode":"manual","shift_time_s":0.4},"axles":[{"wheels":[2,3],"differential":{"kind":"locked"}}]}"#
    );
    assert_eq!(serde_json::from_str::<Drivetrain>(&text).unwrap(), given);
    // A gear change of no time is a crash waiting, a reverse of zero a car that cannot
    // back up: each is refused, by name.
    let e = refused(Vehicle {
        drivetrain: Some(Drivetrain {
            gearbox: Gearbox {
                shift_time_s: Some(0.0),
                ..Gearbox::default()
            },
            ..Drivetrain::default()
        }),
        ..car()
    });
    assert!(e.contains("vehicle.drivetrain.gearbox.shift_time_s"), "{e}");
    let e = refused(Vehicle {
        drivetrain: Some(Drivetrain {
            gearbox: Gearbox {
                reverse: Some(0.0),
                ..Gearbox::default()
            },
            ..Drivetrain::default()
        }),
        ..car()
    });
    assert!(e.contains("vehicle.drivetrain.gearbox.reverse"), "{e}");
    let e = refused(Vehicle {
        drivetrain: Some(Drivetrain {
            gearbox: Gearbox {
                shift_down_rpm: Some(6000.0),
                ..Gearbox::default()
            },
            ..Drivetrain::default()
        }),
        ..car()
    });
    assert!(
        e.contains("vehicle.drivetrain.gearbox.shift_down_rpm") && e.contains("up-shift"),
        "{e}"
    );
    let e = refused(Vehicle {
        drivetrain: Some(Drivetrain {
            engine: Engine {
                idle_rpm: Some(700.0),
                ..Engine::default()
            },
            ..Drivetrain::default()
        }),
        ..car()
    });
    assert!(e.contains("vehicle.drivetrain.engine.idle_rpm"), "{e}");
    let e = refused(Vehicle {
        drivetrain: Some(Drivetrain {
            engine: Engine {
                limiter_rpm: Some(700.0),
                ..Engine::default()
            },
            ..Drivetrain::default()
        }),
        ..car()
    });
    assert!(e.contains("vehicle.drivetrain.engine.limiter_rpm"), "{e}");
    let e = refused(Vehicle {
        drivetrain: Some(Drivetrain {
            engine: Engine {
                torque_curve: vec![
                    TorquePoint {
                        rpm: 1000.0,
                        torque_nm: 100.0,
                    },
                    TorquePoint {
                        rpm: 1000.0,
                        torque_nm: 90.0,
                    },
                ],
                ..Engine::default()
            },
            ..Drivetrain::default()
        }),
        ..car()
    });
    assert!(
        e.contains("vehicle.drivetrain.engine.torque_curve[1].rpm") && e.contains("rises"),
        "{e}"
    );
    let e = refused(Vehicle {
        drivetrain: Some(Drivetrain {
            engine: Engine {
                torque_curve: Vec::new(),
                ..Engine::default()
            },
            ..Drivetrain::default()
        }),
        ..car()
    });
    assert!(e.contains("1 to 32 points"), "{e}");
    let e = refused(Vehicle {
        drivetrain: Some(Drivetrain {
            engine: Engine {
                braking_nm: Some(-1.0),
                ..Engine::default()
            },
            ..Drivetrain::default()
        }),
        ..car()
    });
    assert!(
        e.contains("vehicle.drivetrain.engine.braking_nm") && e.contains("0 to 5000"),
        "{e}"
    );
    let e = refused(Vehicle {
        drivetrain: Some(Drivetrain {
            clutch: crate::Clutch {
                torque_nm: Some(0.0),
            },
            ..Drivetrain::default()
        }),
        ..car()
    });
    assert!(e.contains("vehicle.drivetrain.clutch.torque_nm"), "{e}");
    let e = refused(Vehicle {
        drivetrain: Some(Drivetrain {
            gearbox: Gearbox {
                ratios: vec![0.01],
                ..Gearbox::default()
            },
            ..Drivetrain::default()
        }),
        ..car()
    });
    assert!(
        e.contains("vehicle.drivetrain.gearbox.ratios[0]") && e.contains("0.1 to 15"),
        "{e}"
    );
    let e = refused(Vehicle {
        drivetrain: Some(Drivetrain {
            gearbox: Gearbox {
                ratios: Vec::new(),
                ..Gearbox::default()
            },
            ..Drivetrain::default()
        }),
        ..car()
    });
    assert!(e.contains("1 to 16 forward gears"), "{e}");
}

#[test]
fn the_axles_come_from_the_driven_wheels_or_are_named_and_checked() {
    // Left out: the driven wheels at the same place along the vehicle on one axle, open.
    let axles = Drivetrain::default().axles_over(&car().wheels).unwrap();
    assert_eq!(axles.len(), 1);
    assert_eq!(axles[0].wheels, vec![2, 3]);
    assert_eq!(axles[0].differential, Differential::default());
    // Four driven wheels at two places: two axles, in the order of the wheels.
    let mut four = car();
    for wheel in &mut four.wheels {
        wheel.drive = true;
    }
    let axles = Drivetrain::default().axles_over(&four.wheels).unwrap();
    assert_eq!(axles.len(), 2);
    assert_eq!(axles[0].wheels, vec![0, 1]);
    assert_eq!(axles[1].wheels, vec![2, 3]);
    // Named: checked against the wheels.
    let named = |wheels: Vec<usize>, kind: DifferentialKind| Drivetrain {
        axles: Some(vec![crate::Axle {
            wheels,
            differential: Differential {
                kind,
                ..Differential::default()
            },
        }]),
        ..Drivetrain::default()
    };
    let e = refused(Vehicle {
        drivetrain: Some(named(vec![2, 0], DifferentialKind::Open)),
        ..car()
    });
    assert!(
        e.contains("vehicle.drivetrain.axles[0].wheels[1]") && e.contains("drive true"),
        "{e}"
    );
    // A wheel that is not there, three on an axle, a wheel on two axles, a bias ratio on an
    // open one and a transfer case with one axle are refused.
    let e = refused(Vehicle {
        drivetrain: Some(Drivetrain {
            axles: Some(vec![crate::Axle {
                wheels: vec![2, 3, 0],
                differential: Differential::default(),
            }]),
            ..Drivetrain::default()
        }),
        ..car()
    });
    assert!(
        e.contains("vehicle.drivetrain.axles[0].wheels") && e.contains("one wheel or two"),
        "{e}"
    );
    let e = refused(Vehicle {
        drivetrain: Some(Drivetrain {
            axles: Some(vec![crate::Axle {
                wheels: vec![2, 9],
                differential: Differential::default(),
            }]),
            ..Drivetrain::default()
        }),
        ..car()
    });
    assert!(
        e.contains("vehicle.drivetrain.axles[0].wheels[1]") && e.contains("give 0 to 3"),
        "{e}"
    );
    let e = refused(Vehicle {
        drivetrain: Some(Drivetrain {
            axles: Some(vec![
                crate::Axle {
                    wheels: vec![2],
                    differential: Differential::default(),
                },
                crate::Axle {
                    wheels: vec![2, 3],
                    differential: Differential::default(),
                },
            ]),
            ..Drivetrain::default()
        }),
        ..car()
    });
    assert!(e.contains("already on axles[0]"), "{e}");
    let e = refused(Vehicle {
        drivetrain: Some(Drivetrain {
            axles: Some(vec![crate::Axle {
                wheels: vec![2],
                differential: Differential::default(),
            }]),
            ..Drivetrain::default()
        }),
        ..car()
    });
    assert!(
        e.contains("wheel 3 has drive true and is on no axle"),
        "{e}"
    );
    let e = refused(Vehicle {
        drivetrain: Some(Drivetrain {
            axles: Some(vec![crate::Axle {
                wheels: vec![2, 3],
                differential: Differential {
                    bias_ratio: Some(3.0),
                    ..Differential::default()
                },
            }]),
            ..Drivetrain::default()
        }),
        ..car()
    });
    assert!(
        e.contains("vehicle.drivetrain.axles[0].differential.bias_ratio")
            && e.contains("limited_slip"),
        "{e}"
    );
    let e = refused(Vehicle {
        drivetrain: Some(Drivetrain {
            transfer: Some(Differential {
                kind: DifferentialKind::Locked,
                ..Differential::default()
            }),
            ..Drivetrain::default()
        }),
        ..car()
    });
    assert!(
        e.contains("vehicle.drivetrain.transfer") && e.contains("two axles"),
        "{e}"
    );
    // Three driven wheels at one place cannot be one axle.
    let mut six = car();
    six.wheels[2].drive = true;
    six.wheels.push(Wheel {
        drive: true,
        ..Wheel::at([0.0, 0.0, 1.3])
    });
    let e = refused(Vehicle {
        drivetrain: Some(Drivetrain::default()),
        ..six
    });
    assert!(
        e.contains("vehicle.drivetrain.axles") && e.contains("one wheel or two"),
        "{e}"
    );
    // No wheel at all: refused by name, whatever the axle says (this subtracted with overflow
    // once).
    let error = Drivetrain::default()
        .axles_over(&[])
        .unwrap_err()
        .to_string();
    assert!(error.contains("vehicle.drivetrain.axles"), "{error}");
    let error = named(vec![0], DifferentialKind::Open)
        .axles_over(&[])
        .unwrap_err();
    assert!(
        error.to_string().contains("vehicle.drivetrain.axles"),
        "{error}"
    );
    // No driven wheel at all: refused.
    let mut none = car();
    for wheel in &mut none.wheels {
        wheel.drive = false;
    }
    let e = refused(Vehicle {
        drivetrain: Some(Drivetrain::default()),
        ..none
    });
    assert!(e.contains("at least one driven axle"), "{e}");
    // Four driven wheels with a locked transfer case and lockable axles: fine.
    four.drivetrain = Some(Drivetrain {
        axles: Some(vec![
            crate::Axle {
                wheels: vec![0, 1],
                differential: Differential {
                    lockable: true,
                    ..Differential::default()
                },
            },
            crate::Axle {
                wheels: vec![2, 3],
                differential: Differential {
                    kind: DifferentialKind::LimitedSlip,
                    bias_ratio: Some(2.5),
                    lockable: true,
                },
            },
        ]),
        transfer: Some(Differential {
            kind: DifferentialKind::LimitedSlip,
            bias_ratio: Some(1.5),
            ..Differential::default()
        }),
        ..Drivetrain::default()
    });
    world_with(four.clone()).unwrap().validate().unwrap();
    let text = serde_json::to_string(&four.drivetrain).unwrap();
    assert_eq!(
        text,
        r#"{"axles":[{"wheels":[0,1],"differential":{"lockable":true}},{"wheels":[2,3],"differential":{"kind":"limited_slip","bias_ratio":2.5,"lockable":true}}],"transfer":{"kind":"limited_slip","bias_ratio":1.5}}"#
    );
}

#[test]
fn the_brakes_split_their_torque_by_the_bias_and_are_checked_by_name() {
    // A block left to its defaults: the front wheels are those that steer, and the bias is
    // 0.65. With no steering wheels every wheel gets the same torque.
    let steered = [true, true, false, false];
    let even = Brakes::default();
    assert_eq!(even.torque_nm_or_default(), BRAKE_TORQUE_DEFAULT_NM);
    assert_eq!(even.front_over(&steered).as_ref(), [0, 1]);
    assert_eq!(even.front_over(&[false; 4]).as_ref(), [] as [usize; 0]);
    assert_eq!(even.torque_at(0, 4, &[0, 1]), BRAKE_TORQUE_DEFAULT_NM);
    assert!((even.torque_at(3, 4, &[0, 1]) - 900.0 * 0.35 / 0.65).abs() < 1.0e-9);
    assert_eq!(even.torque_at(3, 4, &[]), BRAKE_TORQUE_DEFAULT_NM);
    // A front share of 0.65 with two front wheels: the front keeps the torque, the rear
    // gets 0.35 over 0.65 of it.
    let biased = Brakes {
        bias: Some(0.65),
        front_wheels: vec![0, 1],
        handbrake_wheels: vec![2, 3],
        ..Brakes::default()
    };
    assert_eq!(biased.front_over(&[false; 4]).as_ref(), [0, 1]);
    // The handbrake: the wheels the block names, or those furthest back.
    assert_eq!(
        biased.handbrake_over(&[-1.3, -1.3, 1.3, 1.3]).as_ref(),
        [2, 3]
    );
    assert_eq!(
        even.handbrake_over(&[-1.3, -1.3, 1.3, 1.3]).as_ref(),
        [2, 3]
    );
    assert_eq!(even.handbrake_over(&[-1.3, -1.3, 1.3, 2.6]).as_ref(), [3]);
    assert_eq!(even.handbrake_over(&[]).as_ref(), [] as [usize; 0]);
    assert!((biased.torque_at(0, 4, &[0, 1]) - 900.0).abs() < 1.0e-9);
    assert!((biased.torque_at(2, 4, &[0, 1]) - 900.0 * 0.35 / 0.65).abs() < 1.0e-9);
    assert!((biased.torque_at(3, 4, &[0, 1]) - 900.0 * 0.35 / 0.65).abs() < 1.0e-9);
    assert_eq!(biased.handbrake_torque_nm_or_default(), 1800.0);
    let mut with = car();
    with.brakes = Some(biased);
    world_with(with.clone()).unwrap().validate().unwrap();
    let text = serde_json::to_string(with.brakes.as_ref().unwrap()).unwrap();
    assert_eq!(
        text,
        r#"{"bias":0.65,"front_wheels":[0,1],"handbrake_wheels":[2,3]}"#
    );
    // A block left to its defaults is the default car's brakes: valid, split by the
    // steering wheels.
    let mut defaulted = car();
    defaulted.brakes = Some(Brakes::default());
    world_with(defaulted).unwrap().validate().unwrap();
    // A bias without front wheels to go by (none steers here), a wheel that is not there, a
    // wheel twice and a torque out of range: refused by name.
    let mut cart = car();
    for wheel in &mut cart.wheels {
        wheel.steer = false;
    }
    let e = refused(Vehicle {
        brakes: Some(Brakes {
            bias: Some(0.7),
            ..Brakes::default()
        }),
        ..cart.clone()
    });
    assert!(e.contains("vehicle.brakes.front_wheels"), "{e}");
    // Even, it needs none.
    cart.brakes = Some(Brakes {
        bias: Some(0.5),
        ..Brakes::default()
    });
    world_with(cart).unwrap().validate().unwrap();
    let e = refused(Vehicle {
        brakes: Some(Brakes {
            front_wheels: vec![0, 4],
            bias: Some(0.6),
            ..Brakes::default()
        }),
        ..car()
    });
    assert!(
        e.contains("vehicle.brakes.front_wheels[1]") && e.contains("give 0 to 3"),
        "{e}"
    );
    let e = refused(Vehicle {
        brakes: Some(Brakes {
            handbrake_wheels: vec![2, 2],
            ..Brakes::default()
        }),
        ..car()
    });
    assert!(
        e.contains("vehicle.brakes.handbrake_wheels[1]") && e.contains("twice"),
        "{e}"
    );
    let e = refused(Vehicle {
        brakes: Some(Brakes {
            torque_nm: Some(0.0),
            ..Brakes::default()
        }),
        ..car()
    });
    assert!(
        e.contains("vehicle.brakes.torque_nm") && e.contains("1 to 100000"),
        "{e}"
    );
    let e = refused(Vehicle {
        brakes: Some(Brakes {
            bias: Some(0.95),
            front_wheels: vec![0],
            ..Brakes::default()
        }),
        ..car()
    });
    assert!(
        e.contains("vehicle.brakes.bias") && e.contains("0.1 to 0.9"),
        "{e}"
    );
    let e = refused(Vehicle {
        brakes: Some(Brakes {
            handbrake_torque_nm: Some(f64::NAN),
            ..Brakes::default()
        }),
        ..car()
    });
    assert!(e.contains("vehicle.brakes.handbrake_torque_nm"), "{e}");
    // A handbrake without a torque of its own has twice the brake's, and zero is allowed.
    let quiet = Brakes {
        handbrake_torque_nm: Some(0.0),
        ..Brakes::default()
    };
    assert_eq!(quiet.handbrake_torque_nm_or_default(), 0.0);
}

/// The parking brake is a flag of the `brakes` block, on unless written off: a block that
/// says nothing has one and writes nothing of it; `false` is written and reads back; anything
/// but a boolean is refused (the commands name the field, `vehicle.set` says).
#[test]
fn a_parking_brake_is_on_unless_the_brakes_say_otherwise() {
    let on = Brakes::default();
    assert!(on.has_parking_brake());
    assert_eq!(serde_json::to_string(&on).unwrap(), "{}");
    let read: Brakes =
        serde_json::from_str(r#"{"torque_nm": 1500.0, "parking_brake": true}"#).unwrap();
    assert!(read.has_parking_brake());
    let off = Brakes {
        parking_brake: false,
        ..Brakes::default()
    };
    assert!(!off.has_parking_brake());
    let text = serde_json::to_string(&Component::Vehicle(Vehicle {
        brakes: Some(off.clone()),
        ..car()
    }))
    .unwrap();
    assert!(
        text.contains(r#""brakes":{"parking_brake":false}"#),
        "{text}"
    );
    let read: Component = serde_json::from_str(&text).unwrap();
    assert_eq!(
        read,
        Component::Vehicle(Vehicle {
            brakes: Some(off),
            ..car()
        })
    );
    world_with(Vehicle {
        brakes: Some(Brakes {
            parking_brake: false,
            ..Brakes::default()
        }),
        ..car()
    })
    .unwrap()
    .validate()
    .unwrap();
    for given in [r#"{"parking_brake": "no"}"#, r#"{"parking_brake": 0}"#] {
        let e = serde_json::from_str::<Brakes>(given)
            .unwrap_err()
            .to_string();
        assert!(e.contains("a boolean"), "{given}: {e}");
    }
}

#[test]
fn unknown_fields_of_the_drivetrain_and_the_brakes_are_refused() {
    for bad in [
        r#"{"type":"vehicle","drivetrain":{"engine":{"curve":[1,2]}}}"#,
        r#"{"type":"vehicle","drivetrain":{"gearbox":{"mode":"auto"}}}"#,
        r#"{"type":"vehicle","drivetrain":{"axles":[{"wheels":[0,1],"diff":{}}]}}"#,
        r#"{"type":"vehicle","drivetrain":{"transfer":{"kind":"spool"}}}"#,
        r#"{"type":"vehicle","brakes":{"bias":"front"}}"#,
        r#"{"type":"vehicle","drivetrain":{"engine":{"torque_curve":[{"rpm":"low","torque_nm":1}]}}}"#,
    ] {
        assert!(
            serde_json::from_str::<Component>(bad).is_err(),
            "accepted: {bad}"
        );
    }
}
