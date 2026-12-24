//! The vehicle component: its JSON, each number written only when it is not the default; the
//! checks of the component and of the entity that carries it (it needs a body); and an
//! entity that is not a body cannot be a vehicle.

use crate::limits::{
    MAX_TEXT_CHARS, SEAT_ROLE_MAX_CHARS, STEER_DAMPING_DEFAULT_NM_S, STEER_HALF_RATE_DEFAULT_MPS,
    STEER_INERTIA_DEFAULT_KG_M2, TRACK_LENGTH_DEFAULT_M, TRACK_SPROCKET_RADIUS_DEFAULT_M,
    TRACK_WIDTH_DEFAULT_M, TYRE_DAMPING_DEFAULT_N_S_PER_M, TYRE_PRESSURE_DEFAULT_KPA,
    TYRE_SIDEWALL_DEFAULT_M, TYRE_WIDTH_DEFAULT_M, VEHICLE_SEATS_MAX, VEHICLE_WHEELS_MAX,
    WHEEL_BUMP_STOP_DEFAULT_M, WHEEL_MASS_DEFAULT_KG, WHEEL_RADIUS_DEFAULT_M,
};
use crate::{
    AntiRollBar, Band, Body, Component, EntityDraft, EntityId, SEAT_HIPS_SHARE, Seat, SeatPosture,
    Shape, Steering, Tracks, Vehicle, Wheel, World, WorldCamera,
};
use gamecraft_math::Portable;

fn shape() -> Component {
    Component::Shape(Shape::default())
}

fn body() -> Component {
    Component::Body(Body::default())
}

/// A car of four wheels: steering wheels in front (the entity's -z, its facing), driven
/// wheels behind.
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

/// A world with a body that is a car, and a crate that is only a shape.
fn world_with_car() -> (World, EntityId, EntityId) {
    let mut w = World::new("w", 1);
    let car = w
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, 0.66, 0.0],
            components: vec![shape(), body(), Component::Vehicle(car())],
            ..EntityDraft::default()
        })
        .unwrap();
    let crate_ = w
        .add_entity(EntityDraft {
            name: "Crate".into(),
            position: [5.0, 0.0, 0.0],
            components: vec![shape()],
            ..EntityDraft::default()
        })
        .unwrap();
    (w, car, crate_)
}

#[test]
fn a_vehicle_is_read_and_written_like_every_component() {
    assert_eq!(Component::Vehicle(car()).kind(), "vehicle");
    assert!(Component::KINDS.contains(&"vehicle"));
    // A wheel at its place with everything else as it comes: the place alone is written.
    let json = serde_json::to_string(&Component::Vehicle(Vehicle::on(vec![Wheel::at([
        0.8, 0.0, -1.3,
    ])])))
    .unwrap();
    assert_eq!(
        json,
        r#"{"type":"vehicle","wheels":[{"position":[0.8,0.0,-1.3]}]}"#
    );
    // Each number given: written in a stable order; the flags only when true.
    let component = Component::Vehicle(Vehicle {
        max_steer_deg: 35.0,
        engine_force_n: 6000.0,
        brake_force_n: 9000.0,
        rolling_resistance: 0.0,
        drag: 40.0,
        wheels: vec![
            Wheel {
                radius_m: 0.4,
                suspension_m: 0.25,
                stiffness: 40.0,
                damping: 4.0,
                friction_slip: 8.0,
                drive: true,
                steer: true,
                position: [-0.8, 0.0, -1.2],
                ..Wheel::default()
            },
            Wheel::at([0.8, 0.0, 1.2]),
        ],
        ..Vehicle::default()
    });
    let text = r#"{"type":"vehicle","wheels":[{"position":[-0.8,0.0,-1.2],"radius_m":0.4,"suspension_m":0.25,"stiffness":40.0,"damping":4.0,"friction_slip":8.0,"drive":true,"steer":true},{"position":[0.8,0.0,1.2]}],"max_steer_deg":35.0,"engine_force_n":6000.0,"brake_force_n":9000.0,"rolling_resistance":0.0,"drag":40.0}"#;
    assert_eq!(serde_json::to_string(&component).unwrap(), text);
    assert_eq!(serde_json::from_str::<Component>(text).unwrap(), component);
    // A default reads back the same as a field left out.
    let left_out = serde_json::from_str::<Component>(
        r#"{"type":"vehicle","wheels":[{"position":[0.8,0,1.2],"radius_m":0.35}]}"#,
    )
    .unwrap();
    assert_eq!(
        left_out,
        Component::Vehicle(Vehicle::on(vec![Wheel::at([0.8, 0.0, 1.2])]))
    );
    assert_eq!(Wheel::default().radius_m, WHEEL_RADIUS_DEFAULT_M);
    // An entity's vehicle is found, and changed.
    let (mut w, car_id, crate_id) = world_with_car();
    assert_eq!(w.entity(car_id).unwrap().vehicle(), Some(&car()));
    assert!(w.entity(crate_id).unwrap().vehicle().is_none());
    w.entity_mut(car_id)
        .unwrap()
        .vehicle_mut()
        .unwrap()
        .max_steer_deg = 30.0;
    assert_eq!(
        w.entity(car_id).unwrap().vehicle().unwrap().max_steer_deg,
        30.0
    );
    w.entity_mut(car_id).unwrap().remove_component("vehicle");
    assert!(w.entity(car_id).unwrap().vehicle().is_none());
}

/// A change of one wheel.
type WheelChange = fn(&mut Wheel);
/// A change of one seat.
type SeatChange = fn(&mut Seat);
/// A change of the vehicle's own numbers.
type VehicleChange = fn(&mut Vehicle);

/// Puts a changed car on the world's car and says what is wrong with it.
fn refused(w: &World, car_id: EntityId, change: impl FnOnce(&mut Vehicle)) -> String {
    let mut w = w.clone();
    let mut vehicle = car();
    change(&mut vehicle);
    w.entity_mut(car_id)
        .unwrap()
        .set_component(Component::Vehicle(vehicle));
    w.validate().unwrap_err().to_string()
}

#[test]
fn a_vehicle_without_a_body_is_refused_and_its_fields_are_checked_by_name() {
    let (w, car_id, crate_id) = world_with_car();
    w.validate().unwrap();
    // Only a body can be a vehicle.
    let mut no_body = w.clone();
    no_body
        .entity_mut(crate_id)
        .unwrap()
        .set_component(Component::Vehicle(car()));
    let e = no_body.validate().unwrap_err().to_string();
    assert!(
        e.contains("components.vehicle") && e.contains("`body`"),
        "{e}"
    );
    // Taking the body off a vehicle is refused the same way.
    let mut no_body = w.clone();
    no_body.entity_mut(car_id).unwrap().remove_component("body");
    let e = no_body.validate().unwrap_err().to_string();
    assert!(e.contains("components.vehicle"), "{e}");

    // No wheels, too many wheels.
    let e = refused(&w, car_id, |v| v.wheels.clear());
    assert!(
        e.contains("vehicle.wheels") && e.contains("at least one wheel"),
        "{e}"
    );
    let e = refused(&w, car_id, |v| {
        v.wheels = (0..VEHICLE_WHEELS_MAX + 1)
            .map(|n| Wheel::at([n as f64, 0.0, 0.0]))
            .collect()
    });
    assert!(
        e.contains("vehicle.wheels") && e.contains(&format!("{VEHICLE_WHEELS_MAX} wheels")),
        "{e}"
    );
    // Each wheel by its number in the list.
    let changes: [(WheelChange, &str); 9] = [
        (|wheel| wheel.position[1] = f64::NAN, "position[1]"),
        (|wheel| wheel.radius_m = 0.0, "radius_m"),
        (|wheel| wheel.radius_m = 51.0, "radius_m"),
        (|wheel| wheel.suspension_m = 0.0, "suspension_m"),
        (|wheel| wheel.stiffness = 0.0, "stiffness"),
        (|wheel| wheel.stiffness = 10_001.0, "stiffness"),
        (|wheel| wheel.damping = -1.0, "damping"),
        (|wheel| wheel.friction_slip = 0.0, "friction_slip"),
        (|wheel| wheel.friction_slip = 101.0, "friction_slip"),
    ];
    for (change, needle) in changes {
        let e = refused(&w, car_id, |v| change(&mut v.wheels[2]));
        assert!(
            e.contains(&format!("vehicle.wheels[2].{needle}")),
            "{needle}: {e}"
        );
    }
    let e = refused(&w, car_id, |v| v.wheels[2].stiffness = 0.0);
    assert!(e.contains("above 0") && e.contains("at least 1"), "{e}");
    let e = refused(&w, car_id, |v| v.wheels[2].friction_slip = 0.0);
    assert!(e.contains("at least 0.1"), "{e}");
    // The vehicle's own numbers.
    let changes: [(VehicleChange, &str); 6] = [
        (|v| v.max_steer_deg = 91.0, "vehicle.max_steer_deg"),
        (|v| v.max_steer_deg = -5.0, "vehicle.max_steer_deg"),
        (|v| v.engine_force_n = -1.0, "vehicle.engine_force_n"),
        (|v| v.brake_force_n = f64::INFINITY, "vehicle.brake_force_n"),
        (|v| v.rolling_resistance = 1.5, "vehicle.rolling_resistance"),
        (|v| v.drag = -0.5, "vehicle.drag"),
    ];
    for (change, needle) in changes {
        let e = refused(&w, car_id, change);
        assert!(e.contains(needle), "{needle}: {e}");
    }
    // Everything at its limit is fine.
    let mut limits = car();
    limits.max_steer_deg = 90.0;
    limits.engine_force_n = 1.0e8;
    limits.brake_force_n = 0.0;
    limits.rolling_resistance = 1.0;
    limits.drag = 1.0e4;
    for wheel in &mut limits.wheels {
        wheel.radius_m = 50.0;
        wheel.suspension_m = 50.0;
        wheel.stiffness = 10_000.0;
        wheel.damping = 500.0;
        wheel.friction_slip = 100.0;
    }
    let mut w = w;
    w.entity_mut(car_id)
        .unwrap()
        .set_component(Component::Vehicle(limits));
    w.validate().unwrap();
}

#[test]
fn unknown_fields_and_wrong_types_are_refused() {
    // A vehicle given without wheels is well-formed (a document may add it and give the
    // wheels after) and refused by the validation, above.
    assert!(serde_json::from_str::<Component>(r#"{"type":"vehicle"}"#).is_ok());
    for bad in [
        r#"{"type":"vehicle","wheels":[{"radius_m":0.3}]}"#,
        r#"{"type":"vehicle","wheels":[{"position":[0.8,0,-1.3],"radiuss":0.3}]}"#,
        r#"{"type":"vehicle","wheels":[{"position":[0.8,"up",-1.3]}],"max_steer":30}"#,
        r#"{"type":"vehicle","wheels":[{"position":[0.8,0,-1.3],"drive":"yes"}]}"#,
        r#"{"type":"vehicle","wheels":{}}"#,
    ] {
        let e = serde_json::from_str::<Component>(bad).unwrap_err();
        assert!(
            e.to_string().contains("unknown")
                || e.to_string().contains("invalid type")
                || e.to_string().contains("missing field"),
            "{bad}: {e}"
        );
    }
    // A document that says so is refused with the sentence of the component.
    let document = r#"{"gamecraft":1,"name":"w","seed":1,"next_entity_id":2,"entities":[{"id":1,"name":"Car","position":[0,0.66,0],"components":[{"type":"shape","kind":"box","size":[1.8,0.6,4]},{"type":"body","mass_kg":1200},{"type":"vehicle","wheels":[{"position":[0.8,0,-1.3],"radius_m":0}]}]}]}"#;
    let e = World::from_json(document).unwrap_err().to_string();
    assert!(e.contains("vehicle.wheels[0].radius_m"), "{e}");
}

/// A car with two seats: a driver's before on the left, a passenger's behind it, each left
/// beside its place.
fn seated_car() -> Vehicle {
    let mut vehicle = car();
    vehicle.seats = vec![
        Seat {
            role: "driver".into(),
            ..Seat::at("driver", [-0.4, 0.1, -0.5], [-1.5, 0.0, -0.5])
        },
        Seat::at("passenger", [0.4, 0.1, 0.8], [1.5, 0.0, 0.8]),
    ];
    vehicle
}

#[test]
fn seats_are_read_and_written_like_the_rest_of_the_component() {
    let json = serde_json::to_string(&Component::Vehicle(seated_car())).unwrap();
    assert_eq!(
        json,
        r#"{"type":"vehicle","wheels":[{"position":[-0.8,0.0,-1.3],"steer":true},{"position":[0.8,0.0,-1.3],"steer":true},{"position":[-0.8,0.0,1.3],"drive":true},{"position":[0.8,0.0,1.3],"drive":true}],"seats":[{"id":"driver","role":"driver","position":[-0.4,0.1,-0.5],"exit":[-1.5,0.0,-0.5]},{"id":"passenger","position":[0.4,0.1,0.8],"exit":[1.5,0.0,0.8]}]}"#
    );
    // A vehicle without seats writes no `seats`, no reach and no prompt: a world that never
    // had one keeps its text.
    let plain = serde_json::to_string(&Component::Vehicle(car())).unwrap();
    assert!(
        !plain.contains("seats") && !plain.contains("enter_"),
        "{plain}"
    );
    // A seat with everything, and its camera: a fixed one, looking forward from above the
    // roof; the yaw and the reach are written when they are not the default.
    let mut vehicle = seated_car();
    vehicle.enter_reach_m = 2.5;
    vehicle.enter_prompt = "Board".into();
    vehicle.seats[1].yaw_deg = 180.0;
    vehicle.seats[1].camera = Some(WorldCamera {
        mode: crate::CameraMode::Fixed,
        position: Some([0.0, 2.0, 3.0]),
        look_at: Some([0.0, 0.5, -8.0]),
        fov_deg: Some(80.0),
        ..WorldCamera::default()
    });
    let text = serde_json::to_string(&Component::Vehicle(vehicle.clone())).unwrap();
    assert_eq!(
        text,
        r#"{"type":"vehicle","wheels":[{"position":[-0.8,0.0,-1.3],"steer":true},{"position":[0.8,0.0,-1.3],"steer":true},{"position":[-0.8,0.0,1.3],"drive":true},{"position":[0.8,0.0,1.3],"drive":true}],"seats":[{"id":"driver","role":"driver","position":[-0.4,0.1,-0.5],"exit":[-1.5,0.0,-0.5]},{"id":"passenger","position":[0.4,0.1,0.8],"exit":[1.5,0.0,0.8],"yaw_deg":180.0,"camera":{"mode":"fixed","fov_deg":80.0,"position":[0.0,2.0,3.0],"look_at":[0.0,0.5,-8.0]}}],"enter_reach_m":2.5,"enter_prompt":"Board"}"#
    );
    assert_eq!(
        serde_json::from_str::<Component>(&text).unwrap(),
        Component::Vehicle(vehicle)
    );
    // The same seat read from a file with the camera's fields in another order.
    let read = serde_json::from_str::<Component>(
        r#"{"type":"vehicle","wheels":[{"position":[0.8,0,-1.3]}],"seats":[{"id":"gunner","position":[0,0.2,0],"exit":[1,0,0],"camera":{"look_at":[0,1,-6],"position":[0,1.5,0],"mode":"fixed"}}]}"#,
    )
    .unwrap();
    let Component::Vehicle(read) = read else {
        panic!("a vehicle");
    };
    let seat = read.seat("gunner").map(|(_, seat)| seat).unwrap();
    assert_eq!(seat.role, "passenger");
    assert_eq!(
        (seat.position, seat.exit),
        ([0.0, 0.2, 0.0], [1.0, 0.0, 0.0])
    );
    assert_eq!(
        seat.camera.as_ref().map(|c| c.position()),
        Some([0.0, 1.5, 0.0])
    );
    assert!(!seat.is_driver());
    assert!(seated_car().seats[0].is_driver());
    // A seat of a file names its position and its exit: neither has a default.
    for needle in ["missing field `position`", "missing field `exit`"] {
        let text = format!(
            r#"{{"type":"vehicle","wheels":[{{"position":[0.8,0,-1.3]}}],"seats":[{{"id":"gunner"{}}}]}}"#,
            if needle.contains("position") {
                ""
            } else {
                r#","position":[0,0.2,0]"#
            }
        );
        let e = serde_json::from_str::<Component>(&text)
            .err()
            .map(|why| why.to_string())
            .unwrap_or_default();
        assert!(e.contains(needle), "{needle}: {e}");
    }
}

#[test]
fn seats_are_checked_by_name_with_the_nearest_valid_value() {
    let (w, car_id, _) = world_with_car();
    // A seat without an id, one named twice, too many seats.
    let e = refused(&w, car_id, |v| {
        v.seats = vec![Seat::at("", [0.0; 3], [1.0, 0.0, 0.0])];
    });
    assert!(
        e.contains("vehicle.seats[0].id") && e.contains("lowercase"),
        "{e}"
    );
    let e = refused(&w, car_id, |v| {
        v.seats = vec![
            Seat::at("driver", [0.0; 3], [1.0, 0.0, 0.0]),
            Seat::at("driver", [0.0, 0.0, 1.0], [1.0, 0.0, 1.0]),
        ];
    });
    assert!(
        e.contains("vehicle.seats[1].id") && e.contains("seats[0]"),
        "{e}"
    );
    let e = refused(&w, car_id, |v| {
        v.seats = (0..VEHICLE_SEATS_MAX + 1)
            .map(|n| Seat::at(&format!("seat_{n}"), [0.0; 3], [1.0, 0.0, 0.0]))
            .collect();
    });
    assert!(
        e.contains("vehicle.seats") && e.contains(&format!("{VEHICLE_SEATS_MAX} seats")),
        "{e}"
    );
    // Each field of a seat.
    let changes: [(SeatChange, &str, &str); 8] = [
        (|s| s.role = "  ".into(), "vehicle.seats[1].role", "driver"),
        (
            |s| s.role = "x".repeat(SEAT_ROLE_MAX_CHARS + 1),
            "vehicle.seats[1].role",
            "32",
        ),
        (
            |s| s.position[2] = f64::NAN,
            "vehicle.seats[1].position[2]",
            "finite",
        ),
        (|s| s.exit[0] = 1e7, "vehicle.seats[1].exit[0]", "1000000"),
        (|s| s.yaw_deg = 181.0, "vehicle.seats[1].yaw_deg", "180"),
        (
            |s| {
                s.camera = Some(WorldCamera {
                    mode: crate::CameraMode::Follow,
                    position: Some([0.0, 5.0, 9.0]),
                    ..WorldCamera::default()
                })
            },
            "vehicle.seats[1].camera.position",
            "applies only to fixed mode",
        ),
        (
            |s| {
                s.camera = Some(WorldCamera {
                    mode: crate::CameraMode::ThirdPerson,
                    look_at: Some([0.0, 0.0, 0.0]),
                    ..WorldCamera::default()
                })
            },
            "vehicle.seats[1].camera.look_at",
            "applies only to fixed mode",
        ),
        (
            |s| {
                s.camera = Some(WorldCamera {
                    mode: crate::CameraMode::Fixed,
                    fov_deg: Some(200.0),
                    ..WorldCamera::default()
                })
            },
            "vehicle.seats[1].camera.fov_deg",
            "150",
        ),
    ];
    for (change, field, needle) in changes {
        let e = refused(&w, car_id, |v| {
            v.seats = seated_car().seats;
            change(&mut v.seats[1]);
        });
        assert!(e.contains(field) && e.contains(needle), "{field}: {e}");
    }
    // The reach and the prompt.
    let e = refused(&w, car_id, |v| v.enter_reach_m = 0.0);
    assert!(
        e.contains("vehicle.enter_reach_m") && e.contains("at least 0.5"),
        "{e}"
    );
    let e = refused(&w, car_id, |v| v.enter_reach_m = 101.0);
    assert!(
        e.contains("vehicle.enter_reach_m") && e.contains("100"),
        "{e}"
    );
    let e = refused(&w, car_id, |v| {
        v.enter_prompt = "p".repeat(MAX_TEXT_CHARS + 1)
    });
    assert!(e.contains("vehicle.enter_prompt"), "{e}");
    // A vehicle with seats and none of the rest is well-formed.
    let (mut w, _, _) = world_with_car();
    w.entity_mut(car_id)
        .unwrap()
        .set_component(Component::Vehicle(seated_car()));
    w.validate().unwrap();
    assert_eq!(VEHICLE_SEATS_MAX, 16);
}

#[test]
fn a_seat_with_an_unknown_field_or_a_wrong_type_is_refused() {
    for bad in [
        r#"{"type":"vehicle","wheels":[{"position":[0.8,0,-1.3]}],"seats":[{"id":"driver","position":[0,0,0],"exit":[1,0,0],"seet":1}]}"#,
        r#"{"type":"vehicle","wheels":[{"position":[0.8,0,-1.3]}],"seats":[{"id":"driver","position":[0,0],"exit":[1,0,0]}]}"#,
        r#"{"type":"vehicle","wheels":[{"position":[0.8,0,-1.3]}],"seats":[{"id":3,"position":[0,0,0],"exit":[1,0,0]}]}"#,
        r#"{"type":"vehicle","wheels":[{"position":[0.8,0,-1.3]}],"seats":[{"id":"driver","position":[0,0,0],"exit":[1,0,0],"camera":{"mode":"fixed","lens":2}}]}"#,
        r#"{"type":"vehicle","wheels":[{"position":[0.8,0,-1.3]}],"enter_reach":"far"}"#,
    ] {
        let e = serde_json::from_str::<Component>(bad).unwrap_err();
        assert!(
            e.to_string().contains("unknown")
                || e.to_string().contains("invalid type")
                || e.to_string().contains("invalid length")
                || e.to_string().contains("camera"),
            "{bad}: {e}"
        );
    }
}

#[test]
fn a_seat_s_weapons_are_read_with_a_default_written_only_when_false_and_checked_by_name() {
    let text = |weapons: &str| {
        format!(
            r#"{{"type":"vehicle","wheels":[{{"position":[0.8,0.0,-1.3]}}],"seats":[{{"id":"driver","position":[0.0,0.1,0.0],"exit":[1.0,0.0,0.0]{weapons}}}]}}"#
        )
    };
    let vehicle = |text: &str| match serde_json::from_str::<Component>(text).unwrap() {
        Component::Vehicle(vehicle) => vehicle,
        _ => panic!("a vehicle"),
    };
    // Left out: the one seated there may use its own weapon, as it always could, and the
    // text of a seat is as it was before the field existed.
    let plain = text("");
    let read = vehicle(&plain);
    assert!(read.seats[0].own_weapons());
    assert_eq!(
        serde_json::to_string(&Component::Vehicle(read)).unwrap(),
        plain
    );
    // False: written after `door`, between it and the mount, and read back the same.
    let quiet = text(r#","door":false,"weapons":false"#);
    let read = vehicle(&quiet);
    assert!(!read.seats[0].own_weapons());
    assert!(!read.seats[0].has_door());
    assert_eq!(
        serde_json::to_string(&Component::Vehicle(read.clone())).unwrap(),
        quiet
    );
    // Built in code: true unless a pack says else, and a world that says so is well-formed.
    assert!(Seat::at("driver", [0.0; 3], [1.0, 0.0, 0.0]).own_weapons());
    assert!(
        !Seat::at("driver", [0.0; 3], [1.0, 0.0, 0.0])
            .with_weapons(false)
            .own_weapons()
    );
    let (mut w, car_id, _) = world_with_car();
    let mut changed = seated_car();
    changed.seats[0].weapons = false;
    w.entity_mut(car_id)
        .unwrap()
        .set_component(Component::Vehicle(changed));
    w.validate().unwrap();
    // Anything but true or false is refused naming the field, from a file and from a
    // command's value, saying what a boolean's refusal says.
    for bad in ["\"no\"", "0", "null", "[false]"] {
        let e = serde_json::from_str::<Component>(&text(&format!(", \"weapons\": {bad}")))
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("`weapons` of a seat must be true or false")
                && e.contains("expected a boolean"),
            "{bad}: {e}"
        );
    }
    let e = serde_json::from_value::<Seat>(serde_json::json!({
        "id": "driver", "position": [0, 0.1, 0], "exit": [1, 0, 0], "weapons": "no"
    }))
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("`weapons` of a seat must be true or false"),
        "{e}"
    );
}

#[test]
fn a_seat_s_posture_cushion_and_feet_are_read_with_defaults_written_only_when_given_and_checked_by_name()
 {
    let text = |fields: &str| {
        format!(
            r#"{{"type":"vehicle","wheels":[{{"position":[0.8,0.0,-1.3]}}],"seats":[{{"id":"driver","position":[0.0,0.1,0.0],"exit":[1.0,0.0,0.0]{fields}}}]}}"#
        )
    };
    let vehicle = |text: &str| match serde_json::from_str::<Component>(text).unwrap() {
        Component::Vehicle(vehicle) => vehicle,
        _ => panic!("a vehicle"),
    };
    // Left out: it sits, posed as today, and the text is as it was before the fields existed.
    let plain = text("");
    let read = vehicle(&plain);
    let seat = &read.seats[0];
    assert_eq!(seat.posture, SeatPosture::Sit);
    assert!(!seat.stands());
    assert_eq!((seat.cushion, seat.feet, seat.fit()), (None, None, None));
    assert_eq!(seat.seated_eye(1.8, 1.65), None);
    assert_eq!(
        serde_json::to_string(&Component::Vehicle(read)).unwrap(),
        plain
    );
    // Given: written after `weapons`, before the mount, and read back the same.
    let fitted = text(r#","weapons":false,"cushion":[0.0,0.4,0.1],"feet":[0.0,0.1,-0.4]"#);
    let read = vehicle(&fitted);
    assert_eq!(
        serde_json::to_string(&Component::Vehicle(read.clone())).unwrap(),
        fitted
    );
    let seat = &read.seats[0];
    // In the occupant's own frame: from the seat's position; the eye over the cushion.
    let fit = seat.fit().unwrap();
    let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-12);
    assert!(near(fit.hips, [0.0, 0.3, 0.1]), "{fit:?}");
    assert!(near(fit.feet.unwrap(), [0.0, 0.0, -0.4]), "{fit:?}");
    let eye = seat.seated_eye(1.8, 1.65).unwrap();
    assert!(
        near(eye, [0.0, 0.4 + 1.65 - SEAT_HIPS_SHARE * 1.8, 0.1]),
        "{eye:?}"
    );
    // Turned with the seat: a bench facing the vehicle's left (90 degrees) has a cushion on
    // the vehicle's -x ahead of its occupant.
    let turned = Seat {
        yaw_deg: 90.0,
        ..Seat::at("bench", [0.0; 3], [1.0, 0.0, 0.0]).with_cushion([-0.2, 0.4, 0.0], None)
    };
    let fit = turned.fit().unwrap();
    assert!(near(fit.hips, [0.0, 0.4, -0.2]), "{fit:?}");
    // A gunner standing in the ring: written, read, and posed standing, with no fit and no
    // seated eye.
    let standing = text(r#","posture":"stand""#);
    let read = vehicle(&standing);
    assert!(read.seats[0].stands());
    assert_eq!(read.seats[0].fit(), None);
    assert_eq!(read.seats[0].seated_eye(1.8, 1.65), None);
    assert_eq!(
        serde_json::to_string(&Component::Vehicle(read)).unwrap(),
        standing
    );
    assert!(
        Seat::at("ring", [0.0; 3], [1.0, 0.0, 0.0])
            .standing()
            .stands()
    );
    // A posture that is not one is refused naming the field and its values.
    for bad in ["\"kneel\"", "1", "null", "[\"sit\"]"] {
        let e = serde_json::from_str::<Component>(&text(&format!(r#","posture":{bad}"#)))
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("`posture` of a seat must be \"sit\" or \"stand\""),
            "{bad}: {e}"
        );
    }
    // The checks of the world name the field.
    let refused = |seat: Seat| {
        let (mut w, car_id, _) = world_with_car();
        let mut changed = seated_car();
        changed.seats[0] = seat;
        w.entity_mut(car_id)
            .unwrap()
            .set_component(Component::Vehicle(changed));
        w.validate().map(|_| ()).map_err(|e| e.to_string())
    };
    let base = || Seat::at("driver", [0.0, 0.1, 0.0], [1.0, 0.0, 0.0]);
    assert_eq!(refused(base().with_cushion([0.0, 0.5, 0.1], None)), Ok(()));
    for (seat, field) in [
        (
            base().with_cushion([0.0, 0.05, 0.1], None),
            "vehicle.seats[0].cushion[1]",
        ),
        (
            base().with_cushion([0.0, 1.7, 0.1], None),
            "vehicle.seats[0].cushion[1]",
        ),
        (
            base().with_cushion([0.0, 0.5, 0.1], Some([0.0, 0.6, -0.3])),
            "vehicle.seats[0].cushion[1]",
        ),
        (
            base().with_cushion([2.0, 0.5, 0.0], None),
            "vehicle.seats[0].cushion",
        ),
        (
            base().with_cushion([0.0, 0.5, 0.0], Some([0.0, 0.1, -2.0])),
            "vehicle.seats[0].feet",
        ),
        (
            base().with_cushion([f64::NAN, 0.5, 0.0], None),
            "vehicle.seats[0].cushion[0]",
        ),
        (
            Seat {
                feet: Some([0.0, 0.1, -0.3]),
                ..base()
            },
            "vehicle.seats[0].feet",
        ),
        (
            base().standing().with_cushion([0.0, 0.5, 0.1], None),
            "vehicle.seats[0].cushion",
        ),
    ] {
        let e = refused(seat.clone()).unwrap_err();
        assert!(e.contains(field), "{seat:?}: {e}");
    }
}

/// A wheel with a tyre: every field of step 1 given.
fn tyred() -> Wheel {
    Wheel {
        spring_n_per_m: Some(36_000.0),
        bump_n_s_per_m: Some(2_000.0),
        rebound_n_s_per_m: Some(4_000.0),
        travel_m: Some(0.1),
        bump_stop_m: Some(0.04),
        wheel_mass_kg: Some(35.0),
        tyre_pressure_kpa: Some(220.0),
        tyre_width_m: Some(0.205),
        tyre_sidewall_m: Some(0.123),
        tyre_damping_n_s_per_m: Some(200.0),
        ..Wheel::at([0.8, 0.0, -1.3])
    }
}

#[test]
fn the_suspension_and_tyre_fields_are_written_only_when_given() {
    // A wheel of an old file: none of the fields of step 1, so the text is as it was.
    let json = serde_json::to_string(&Component::Vehicle(car())).unwrap();
    assert_eq!(
        json,
        r#"{"type":"vehicle","wheels":[{"position":[-0.8,0.0,-1.3],"steer":true},{"position":[0.8,0.0,-1.3],"steer":true},{"position":[-0.8,0.0,1.3],"drive":true},{"position":[0.8,0.0,1.3],"drive":true}]}"#
    );
    assert!(!json.contains("wheel_substeps") && !json.contains("anti_roll"));
    assert_eq!(Vehicle::default().wheel_substeps, 8);
    assert!(tyred().has_tyre());
    assert!(!Wheel::at([0.0; 3]).has_tyre());
    // Each field given: written in a stable order; read back the same.
    let component = Component::Vehicle(Vehicle {
        wheels: vec![tyred()],
        wheel_substeps: 4,
        anti_roll: vec![AntiRollBar {
            wheels: [0, 1],
            n_per_m: 15_000.0,
        }],
        ..Vehicle::default()
    });
    let text = r#"{"type":"vehicle","wheels":[{"position":[0.8,0.0,-1.3],"spring_n_per_m":36000.0,"bump_n_s_per_m":2000.0,"rebound_n_s_per_m":4000.0,"travel_m":0.1,"bump_stop_m":0.04,"wheel_mass_kg":35.0,"tyre_pressure_kpa":220.0,"tyre_width_m":0.205,"tyre_sidewall_m":0.123,"tyre_damping_n_s_per_m":200.0}],"wheel_substeps":4,"anti_roll":[{"wheels":[0,1],"n_per_m":15000.0}]}"#;
    assert_eq!(serde_json::to_string(&component).unwrap(), text);
    assert_eq!(serde_json::from_str::<Component>(text).unwrap(), component);
    // Any tyre field gives the wheel a tyre; the rest take their defaults.
    let one = serde_json::from_str::<Component>(
        r#"{"type":"vehicle","wheels":[{"position":[0.8,0,1.2],"wheel_mass_kg":40}]}"#,
    )
    .unwrap();
    let Component::Vehicle(one) = one else {
        panic!()
    };
    assert!(one.wheels[0].has_tyre());
    assert_eq!(one.wheels[0].wheel_mass_kg, Some(40.0));
    assert_eq!(one.wheels[0].tyre_pressure_kpa, None);
    assert_eq!(
        (
            WHEEL_MASS_DEFAULT_KG,
            TYRE_PRESSURE_DEFAULT_KPA,
            TYRE_WIDTH_DEFAULT_M,
            TYRE_SIDEWALL_DEFAULT_M,
            TYRE_DAMPING_DEFAULT_N_S_PER_M,
            WHEEL_BUMP_STOP_DEFAULT_M
        ),
        (35.0, 220.0, 0.205, 0.123, 200.0, 0.05)
    );
}

#[test]
fn the_suspension_and_tyre_fields_are_checked_by_name_with_the_nearest_valid_value() {
    let (w, car_id, _) = world_with_car();
    let changes: [(WheelChange, &str, &str); 19] = [
        (
            |wheel| wheel.spring_n_per_m = Some(0.0),
            "spring_n_per_m",
            "at least 1",
        ),
        (
            |wheel| wheel.spring_n_per_m = Some(-5.0),
            "spring_n_per_m",
            "from 0 to",
        ),
        (
            |wheel| wheel.spring_n_per_m = Some(2.0e8),
            "spring_n_per_m",
            "100000000",
        ),
        (
            |wheel| wheel.bump_n_s_per_m = Some(-1.0),
            "bump_n_s_per_m",
            "from 0 to",
        ),
        (
            |wheel| wheel.rebound_n_s_per_m = Some(f64::NAN),
            "rebound_n_s_per_m",
            "finite",
        ),
        (|wheel| wheel.travel_m = Some(0.0), "travel_m", "above 0"),
        (
            |wheel| wheel.bump_stop_m = Some(0.0),
            "bump_stop_m",
            "above 0",
        ),
        (
            |wheel| wheel.wheel_mass_kg = Some(0.5),
            "wheel_mass_kg",
            "at least 1",
        ),
        (
            |wheel| wheel.tyre_pressure_kpa = Some(-1.0),
            "tyre_pressure_kpa",
            "from 0 to 1500",
        ),
        (
            |wheel| wheel.tyre_pressure_kpa = Some(1600.0),
            "tyre_pressure_kpa",
            "1500",
        ),
        (
            |wheel| wheel.tyre_width_m = Some(0.01),
            "tyre_width_m",
            "from 0.05 to",
        ),
        (
            |wheel| wheel.tyre_sidewall_m = Some(0.5),
            "tyre_sidewall_m",
            "below the wheel's radius_m",
        ),
        (
            |wheel| wheel.tyre_damping_n_s_per_m = Some(-1.0),
            "tyre_damping_n_s_per_m",
            "from 0 to",
        ),
        (
            |wheel| {
                wheel.travel_m = Some(0.06);
                wheel.bump_stop_m = Some(0.06);
            },
            "bump_stop_m",
            "within the wheel's travel_m",
        ),
        (|wheel| wheel.stiffness = 10_001.0, "stiffness", "10000"),
        (|wheel| wheel.damping = 501.0, "damping", "500"),
        (
            |wheel| wheel.tyre_sidewall_m = Some(0.35),
            "tyre_sidewall_m",
            "below the wheel's radius_m",
        ),
        (
            |wheel| wheel.spring_n_per_m = Some(f64::INFINITY),
            "spring_n_per_m",
            "finite",
        ),
        (
            |wheel| wheel.wheel_mass_kg = Some(3000.0),
            "wheel_mass_kg",
            "2000",
        ),
    ];
    for (change, needle, expected) in changes {
        let mut vehicle = car();
        change(&mut vehicle.wheels[1]);
        let mut w = w.clone();
        w.entity_mut(car_id)
            .unwrap()
            .set_component(Component::Vehicle(vehicle));
        let e = w.validate().unwrap_err().to_string();
        assert!(
            e.contains(&format!("vehicle.wheels[1].{needle}")) && e.contains(expected),
            "{needle}: {e}"
        );
    }
    // The stop within the travel the wheel does not name: the rest length.
    let e = refused(&w, car_id, |v| v.wheels[0].bump_stop_m = Some(0.31));
    assert!(
        e.contains("vehicle.wheels[0].bump_stop_m") && e.contains("travel_m"),
        "{e}"
    );
    // The vehicle's own: the substeps and the bars.
    let changes: [(VehicleChange, &str, &str); 6] = [
        (
            |v| v.wheel_substeps = 0,
            "vehicle.wheel_substeps",
            "from 1 to 32",
        ),
        (|v| v.wheel_substeps = 33, "vehicle.wheel_substeps", "32"),
        (
            |v| {
                v.anti_roll = vec![AntiRollBar {
                    wheels: [0, 4],
                    n_per_m: 1.0,
                }]
            },
            "vehicle.anti_roll[0].wheels[1]",
            "below the vehicle's 4 wheels",
        ),
        (
            |v| {
                v.anti_roll = vec![AntiRollBar {
                    wheels: [1, 1],
                    n_per_m: 1.0,
                }]
            },
            "vehicle.anti_roll[0].wheels",
            "must be different",
        ),
        (
            |v| {
                v.anti_roll = vec![
                    AntiRollBar {
                        wheels: [0, 1],
                        n_per_m: 1.0,
                    },
                    AntiRollBar {
                        wheels: [1, 2],
                        n_per_m: 1.0,
                    },
                ];
            },
            "vehicle.anti_roll[1].wheels[0]",
            "already",
        ),
        (
            |v| {
                v.anti_roll = vec![AntiRollBar {
                    wheels: [0, 1],
                    n_per_m: -1.0,
                }]
            },
            "vehicle.anti_roll[0].n_per_m",
            "from 0 to",
        ),
    ];
    for (change, needle, expected) in changes {
        let e = refused(&w, car_id, change);
        assert!(e.contains(needle) && e.contains(expected), "{needle}: {e}");
    }
    // Everything at its limit is fine, and so is a tyred car.
    let mut limits = car();
    limits.wheel_substeps = 32;
    limits.anti_roll = vec![
        AntiRollBar {
            wheels: [0, 1],
            n_per_m: 1.0e8,
        },
        AntiRollBar {
            wheels: [2, 3],
            n_per_m: 0.0,
        },
    ];
    for wheel in &mut limits.wheels {
        wheel.stiffness = 10_000.0;
        wheel.damping = 500.0;
        wheel.spring_n_per_m = Some(1.0e8);
        wheel.bump_n_s_per_m = Some(0.0);
        wheel.rebound_n_s_per_m = Some(1.0e6);
        wheel.travel_m = Some(50.0);
        wheel.bump_stop_m = Some(49.0);
        wheel.tyre_pressure_kpa = Some(0.0);
        wheel.tyre_width_m = Some(2.0);
        wheel.tyre_sidewall_m = Some(0.34);
        wheel.tyre_damping_n_s_per_m = Some(5000.0);
        wheel.wheel_mass_kg = Some(2000.0);
    }
    let mut w = w;
    w.entity_mut(car_id)
        .unwrap()
        .set_component(Component::Vehicle(limits));
    w.validate().unwrap();
    let mut w2 = w.clone();
    w2.entity_mut(car_id)
        .unwrap()
        .set_component(Component::Vehicle(Vehicle {
            wheels: vec![tyred()],
            ..Vehicle::default()
        }));
    w2.validate().unwrap();
}

#[test]
fn a_bar_with_an_unknown_field_or_a_wrong_shape_is_refused() {
    for bad in [
        r#"{"type":"vehicle","wheels":[{"position":[0.8,0,-1.3]},{"position":[0.8,0,1.3]}],"anti_roll":[{"wheels":[0,1],"stiff":1}]}"#,
        r#"{"type":"vehicle","wheels":[{"position":[0.8,0,-1.3]},{"position":[0.8,0,1.3]}],"anti_roll":[{"wheels":[0],"n_per_m":1}]}"#,
        r#"{"type":"vehicle","wheels":[{"position":[0.8,0,-1.3]},{"position":[0.8,0,1.3]}],"anti_roll":[{"wheels":[0,1],"n_per_m":"soft"}]}"#,
        r#"{"type":"vehicle","wheels":[{"position":[0.8,0,-1.3]}],"wheel_substeps":"eight"}"#,
        r#"{"type":"vehicle","wheels":[{"position":[0.8,0,-1.3],"spring_per_m":3}]}"#,
    ] {
        let e = serde_json::from_str::<Component>(bad).unwrap_err();
        assert!(!e.to_string().is_empty(), "{bad}");
    }
}

/// A wheel with every field of the tyre's grip of step 2.
fn gripped() -> Wheel {
    Wheel {
        peak_friction: Some(1.2),
        load_sensitivity: Some(0.05),
        reference_load_n: Some(3500.0),
        cornering_stiffness_n_per_rad: Some(50_000.0),
        slip_stiffness: Some(18.0),
        relaxation_length_m: Some(0.3),
        lateral_shape: Some(1.4),
        lateral_curvature: Some(-1.0),
        longitudinal_shape: Some(1.5),
        longitudinal_curvature: Some(0.5),
        ..tyred()
    }
}

#[test]
fn the_grip_fields_are_written_only_when_given_and_checked_by_name_with_the_nearest_valid_value() {
    // A wheel of a file written before step 2: no field of the grip, the text as it was.
    let json = serde_json::to_string(&Component::Vehicle(car())).unwrap();
    for field in [
        "peak_friction",
        "load_sensitivity",
        "reference_load_n",
        "cornering_stiffness_n_per_rad",
        "slip_stiffness",
        "relaxation_length_m",
        "lateral_shape",
        "lateral_curvature",
        "longitudinal_shape",
        "longitudinal_curvature",
    ] {
        assert!(!json.contains(field), "{field}: {json}");
    }
    // Each given: written in a stable order after the tyre's, and read back the same.
    let component = Component::Vehicle(Vehicle {
        wheels: vec![gripped()],
        ..Vehicle::default()
    });
    let text = serde_json::to_string(&component).unwrap();
    assert!(
        text.ends_with(
            r#""tyre_damping_n_s_per_m":200.0,"peak_friction":1.2,"load_sensitivity":0.05,"reference_load_n":3500.0,"cornering_stiffness_n_per_rad":50000.0,"slip_stiffness":18.0,"relaxation_length_m":0.3,"lateral_shape":1.4,"lateral_curvature":-1.0,"longitudinal_shape":1.5,"longitudinal_curvature":0.5}]}"#
        ),
        "{text}"
    );
    let back: Component = serde_json::from_str(&text).unwrap();
    assert_eq!(back, component);
    // Out of range: by name, with the range.
    let (w, car_id, _) = world_with_car();
    let changes: [(WheelChange, &str, &str); 10] = [
        (
            |wheel| wheel.peak_friction = Some(0.0),
            "peak_friction",
            "from 0.01 to 5",
        ),
        (
            |wheel| wheel.load_sensitivity = Some(2.0),
            "load_sensitivity",
            "from 0 to 1",
        ),
        (
            |wheel| wheel.reference_load_n = Some(50.0),
            "reference_load_n",
            "from 100 to",
        ),
        (
            |wheel| wheel.cornering_stiffness_n_per_rad = Some(f64::NAN),
            "cornering_stiffness_n_per_rad",
            "finite",
        ),
        (
            |wheel| wheel.slip_stiffness = Some(600.0),
            "slip_stiffness",
            "500",
        ),
        (
            |wheel| wheel.relaxation_length_m = Some(0.0),
            "relaxation_length_m",
            "from 0.01 to 5",
        ),
        (
            |wheel| wheel.lateral_shape = Some(2.5),
            "lateral_shape",
            "from 1 to 2",
        ),
        (
            |wheel| wheel.longitudinal_shape = Some(0.5),
            "longitudinal_shape",
            "from 1 to 2",
        ),
        (
            |wheel| wheel.lateral_curvature = Some(1.0),
            "lateral_curvature",
            "from -5 to 0.9",
        ),
        (
            |wheel| wheel.longitudinal_curvature = Some(f64::INFINITY),
            "longitudinal_curvature",
            "finite",
        ),
    ];
    for (change, needle, expected) in changes {
        let mut vehicle = car();
        change(&mut vehicle.wheels[1]);
        let mut w = w.clone();
        w.entity_mut(car_id)
            .unwrap()
            .set_component(Component::Vehicle(vehicle));
        let e = w.validate().unwrap_err().to_string();
        assert!(
            e.contains(&format!("vehicle.wheels[1].{needle}")) && e.contains(expected),
            "{needle}: {e}"
        );
    }
    // In range on a wheel without a tyre too: the grip is any wheel's.
    let mut vehicle = car();
    vehicle.wheels[0].peak_friction = Some(0.8);
    vehicle.wheels[0].slip_stiffness = Some(0.1);
    let mut w = w.clone();
    w.entity_mut(car_id)
        .unwrap()
        .set_component(Component::Vehicle(vehicle));
    w.validate().unwrap();
}

#[test]
fn a_tyre_s_pneumatic_trail_and_the_steering_s_inertia_and_damping_are_written_only_when_given() {
    // A wheel of a file written before step 8: no trail in its text.
    let json = serde_json::to_string(&Component::Vehicle(car())).unwrap();
    assert!(!json.contains("pneumatic_trail_m"), "{json}");
    // Given: written after the grip, and read back the same.
    let mut wheel = gripped();
    wheel.pneumatic_trail_m = Some(0.05);
    let component = Component::Vehicle(Vehicle {
        wheels: vec![wheel],
        ..Vehicle::default()
    });
    let text = serde_json::to_string(&component).unwrap();
    assert!(
        text.ends_with(r#""longitudinal_curvature":0.5,"pneumatic_trail_m":0.05}]}"#),
        "{text}"
    );
    assert_eq!(serde_json::from_str::<Component>(&text).unwrap(), component);
    // The steering: its inertia and damping are written only when they are not the defaults,
    // and a damping of 0 is a number given, so it is written.
    fn steering(inertia_kg_m2: f64, damping_nm_s: f64) -> Steering {
        Steering {
            rate_dps: 60.0,
            half_rate_mps: STEER_HALF_RATE_DEFAULT_MPS,
            inertia_kg_m2,
            damping_nm_s,
        }
    }
    let with = |steering: Steering| {
        Component::Vehicle(Vehicle {
            steering: Some(steering),
            ..car()
        })
    };
    let text = serde_json::to_string(&with(steering(
        STEER_INERTIA_DEFAULT_KG_M2,
        STEER_DAMPING_DEFAULT_NM_S,
    )))
    .unwrap();
    assert!(text.contains(r#""steering":{"rate_dps":60.0}"#), "{text}");
    let read = |fields: &str| {
        serde_json::from_str::<Component>(&format!(
            r#"{{"type":"vehicle","wheels":[{{"position":[0.8,0.0,-1.3],"steer":true}}],"steering":{{"rate_dps":60.0{fields}}}}}"#
        ))
        .unwrap()
    };
    let given = read(r#","inertia_kg_m2":2.5,"damping_nm_s":0.0"#);
    let text = serde_json::to_string(&given).unwrap();
    assert!(
        text.contains(r#""steering":{"rate_dps":60.0,"inertia_kg_m2":2.5,"damping_nm_s":0.0}"#),
        "{text}"
    );
    assert_eq!(serde_json::from_str::<Component>(&text).unwrap(), given);
    // Left out, the two are the defaults, as given explicitly.
    assert_eq!(
        read(""),
        read(&format!(
            r#","inertia_kg_m2":{},"damping_nm_s":{}"#,
            STEER_INERTIA_DEFAULT_KG_M2, STEER_DAMPING_DEFAULT_NM_S
        ))
    );
    // Out of range: by name, with the range.
    let (w, car_id, _) = world_with_car();
    for (needle, expected, change) in [
        (
            "vehicle.wheels[1].pneumatic_trail_m",
            "from 0 to 5",
            (|vehicle: &mut Vehicle| vehicle.wheels[1].pneumatic_trail_m = Some(-0.01))
                as VehicleChange,
        ),
        (
            "vehicle.wheels[3].pneumatic_trail_m",
            "from 0 to 5",
            (|vehicle: &mut Vehicle| vehicle.wheels[3].pneumatic_trail_m = Some(6.0))
                as VehicleChange,
        ),
        (
            "vehicle.steering.inertia_kg_m2",
            "from 0.05 to 1000",
            (|vehicle: &mut Vehicle| {
                vehicle.steering = Some(steering(0.01, STEER_DAMPING_DEFAULT_NM_S))
            }) as VehicleChange,
        ),
        (
            "vehicle.steering.damping_nm_s",
            "from 0 to",
            (|vehicle: &mut Vehicle| {
                vehicle.steering = Some(steering(STEER_INERTIA_DEFAULT_KG_M2, -5.0))
            }) as VehicleChange,
        ),
    ] {
        let e = refused(&w, car_id, change);
        assert!(e.contains(needle) && e.contains(expected), "{needle}: {e}");
    }
}

/// A tracked vehicle: five road wheels a side, the left band's wheels 0 to 4 and the right
/// band's 5 to 9, all of them tyre-less rays on struts.
fn tracked() -> Vehicle {
    let mut wheels = Vec::new();
    for x in [-1.25, 1.25] {
        for z in [-1.68, -0.84, 0.0, 0.84, 1.68] {
            wheels.push(Wheel::at([x, 0.0, z]));
        }
    }
    let band = |first: usize| Band {
        wheels: (first..first + 5).collect(),
        ..Band::default()
    };
    Vehicle {
        tracks: Some(Tracks {
            left: band(0),
            right: band(5),
        }),
        ..Vehicle::on(wheels)
    }
}

#[test]
fn the_tracks_block_is_written_only_where_given_and_read_back() {
    // A vehicle without the block writes no `tracks`; one with it writes each band's road
    // wheels and, where they are not the default, its length, width and sprocket; the grip
    // numbers only where given.
    let (w, car_id, _) = world_with_car();
    let as_was = w.entity(car_id).unwrap().vehicle().cloned().unwrap();
    let text = serde_json::to_string(&Component::Vehicle(as_was)).unwrap();
    assert!(!text.contains("tracks"), "{text}");
    let given = tracked();
    let text = serde_json::to_string(&given).unwrap();
    assert!(
        text.contains(r#""tracks":{"left":{"wheels":[0,1,2,3,4]},"right":{"wheels":[5,6,7,8,9]}}"#),
        "{text}"
    );
    assert_eq!(serde_json::from_str::<Vehicle>(&text).unwrap(), given);
    // Left out, the numbers are the defaults, as given explicitly.
    let mut explicit = tracked();
    explicit.tracks = Some(Tracks {
        left: Band {
            length_m: TRACK_LENGTH_DEFAULT_M,
            width_m: TRACK_WIDTH_DEFAULT_M,
            sprocket_radius_m: TRACK_SPROCKET_RADIUS_DEFAULT_M,
            peak_friction: None,
            shear_m: None,
            relaxation_length_m: None,
            wheels: (0..5).collect(),
        },
        right: Band {
            length_m: TRACK_LENGTH_DEFAULT_M,
            width_m: TRACK_WIDTH_DEFAULT_M,
            sprocket_radius_m: TRACK_SPROCKET_RADIUS_DEFAULT_M,
            peak_friction: None,
            shear_m: None,
            relaxation_length_m: None,
            wheels: (5..10).collect(),
        },
    });
    let text = serde_json::to_string(&explicit).unwrap();
    assert!(
        text.contains(r#""tracks":{"left":{"wheels":[0,1,2,3,4]},"right":{"wheels":[5,6,7,8,9]}}"#),
        "{text}"
    );
    assert_eq!(serde_json::from_str::<Vehicle>(&text).unwrap(), explicit);
    // Given: written, and round-tripped.
    let mut tuned = tracked();
    tuned.tracks = Some(Tracks {
        left: Band {
            length_m: 3.6,
            width_m: 0.6,
            sprocket_radius_m: 0.32,
            peak_friction: Some(0.7),
            shear_m: Some(0.003),
            relaxation_length_m: Some(0.25),
            wheels: (0..5).collect(),
        },
        right: Band::default(),
    });
    let text = serde_json::to_string(&tuned).unwrap();
    assert!(
        text.contains(
            r#""left":{"wheels":[0,1,2,3,4],"length_m":3.6,"width_m":0.6,"sprocket_radius_m":0.32,"peak_friction":0.7,"shear_m":0.003,"relaxation_length_m":0.25}"#
        ),
        "{text}"
    );
    assert_eq!(serde_json::from_str::<Vehicle>(&text).unwrap(), tuned);
}

#[test]
fn the_tracks_block_is_checked_by_name_with_the_nearest_valid_value() {
    // Each number in its range; a band has road wheels that are there, each on one band
    // only, and a road wheel carries no tyre of its own.
    let (w, car_id, _) = world_with_car();
    // The left band on wheels 0 and 1, the right on 2 and 3, unless a case says else.
    let left = |change: fn(&mut Band)| -> Band {
        let mut band = Band {
            wheels: vec![0, 1],
            ..Band::default()
        };
        change(&mut band);
        band
    };
    let right = |change: fn(&mut Band)| -> Band {
        let mut band = Band {
            wheels: vec![2, 3],
            ..Band::default()
        };
        change(&mut band);
        band
    };
    let bare = |wheels: &[usize]| -> Band {
        Band {
            wheels: wheels.to_vec(),
            ..Band::default()
        }
    };
    let both = |left: Band, right: Band| Some(Tracks { left, right });
    for (needle, expected, tracks) in [
        (
            "vehicle.tracks.left.length_m",
            "from 0.2 to 20",
            both(left(|t| t.length_m = 0.1), right(|_| {})),
        ),
        (
            "vehicle.tracks.left.width_m",
            "from 0.05 to 2",
            both(left(|t| t.width_m = 3.0), right(|_| {})),
        ),
        (
            "vehicle.tracks.right.sprocket_radius_m",
            "from 0.02 to 2",
            both(left(|_| {}), right(|t| t.sprocket_radius_m = 0.0)),
        ),
        (
            "vehicle.tracks.left.peak_friction",
            "from 0.01 to 5",
            both(left(|t| t.peak_friction = Some(6.0)), right(|_| {})),
        ),
        (
            "vehicle.tracks.left.shear_m",
            "from 0.0001 to 0.05",
            both(left(|t| t.shear_m = Some(0.0)), right(|_| {})),
        ),
        (
            "vehicle.tracks.left.relaxation_length_m",
            "from 0.01 to 5",
            both(left(|t| t.relaxation_length_m = Some(0.001)), right(|_| {})),
        ),
        (
            "vehicle.tracks.left.wheels",
            "at least one road wheel",
            both(bare(&[]), right(|_| {})),
        ),
        (
            "vehicle.tracks.right.wheels[2]",
            "below the vehicle's 4 wheels",
            both(left(|_| {}), bare(&[2, 3, 4])),
        ),
        (
            "vehicle.tracks.left.wheels[2]",
            "twice",
            both(bare(&[0, 1, 1]), right(|_| {})),
        ),
        (
            "vehicle.tracks.right.wheels[2]",
            "tracks.left",
            both(bare(&[0, 1]), bare(&[2, 3, 0])),
        ),
    ] {
        let e = refused(&w, car_id, |vehicle| vehicle.tracks = tracks.clone());
        assert!(e.contains(needle) && e.contains(expected), "{needle}: {e}");
    }
    // A road wheel with a tyre of its own: refused, naming the wheel.
    let mut tyred = tracked();
    if let Some(wheel) = tyred.wheels.get_mut(2) {
        wheel.tyre_pressure_kpa = Some(220.0);
    }
    let mut w2 = w.clone();
    w2.entity_mut(car_id)
        .unwrap()
        .set_component(Component::Vehicle(tyred));
    let e = w2.validate().unwrap_err().to_string();
    assert!(
        e.contains("vehicle.wheels[2].tyre_pressure_kpa") && e.contains("road wheel"),
        "{e}"
    );
    // A band with an unknown field or of the wrong shape is refused.
    for text in [
        r#"{"wheels":[0,1,2,3],"grip":1}"#,
        r#"{"wheels":"all"}"#,
        r#"{"length_m":4.0}"#,
    ] {
        let full = format!(r#"{{"wheels":{text}}}"#);
        let e = serde_json::from_str::<Tracks>(&full)
            .unwrap_err()
            .to_string();
        assert!(!e.is_empty());
    }
    let e = serde_json::from_str::<Tracks>(r#"{"left":{"wheels":[0]},"middle":{"wheels":[1]}}"#)
        .unwrap_err()
        .to_string();
    assert!(e.contains("middle"), "{e}");
}

/// What a seat asks of the picture beside its posture (requests 114 and 119): a clip of the
/// occupant's own, where its hands go and on which part, and the steering wheel. Written only
/// when given, refused by name, and nothing of them moves a seat that says nothing.
#[test]
fn a_seat_s_clip_hands_and_steering_wheel_are_written_only_when_given_and_checked_by_name() {
    let text = |fields: &str| {
        format!(
            r#"{{"type":"vehicle","wheels":[{{"position":[0.8,0.0,-1.3]}}],"seats":[{{"id":"driver","position":[0.0,0.1,0.0],"exit":[1.0,0.0,0.0]{fields}}}]}}"#
        )
    };
    let read = |fields: &str| serde_json::from_str::<Component>(&text(fields)).unwrap();
    let (w, car_id, _) = world_with_car();
    let check = |component: Component| {
        let mut w = w.clone();
        w.entity_mut(car_id).unwrap().set_component(component);
        w.validate().map_err(|e| e.to_string())
    };
    let mount = r#","mount":{"ring":"ring","cradle":"cradle","trunnion":[0.0,1.0,0.0],"muzzle":[0.0,1.0,-1.0],"launcher":{}}"#;
    let wheel = r#","steering_wheel":{"at":[0.0,0.9,-0.4],"axis":[0.0,0.5,1.0]}"#;
    for given in [
        String::new(),
        r#","clip":"cabin_sit""#.to_string(),
        r#","hands":{"left":{"at":[-0.1,0.9,-0.4]}}"#.to_string(),
        format!(r#","hands":{{"right":{{"at":[0.1,0.9,-0.4],"on":"steering_wheel"}}}}{wheel}"#),
    ] {
        let component = read(&given);
        assert_eq!(serde_json::to_string(&component).unwrap(), text(&given));
        check(component).unwrap_or_else(|e| panic!("{given}: {e}"));
    }
    let on = |part: &str| format!(r#","hands":{{"left":{{"at":[0.0,1.0,0.3],"on":"{part}"}}}}"#);
    for part in ["ring", "cradle"] {
        check(read(&(on(part) + mount))).unwrap();
    }
    for (given, says) in [
        (r#","clip":" ""#.to_string(), "vehicle.seats[0].clip"),
        (on("ring"), "the seat has no `mount` to carry it"),
        (on("cradle"), "vehicle.seats[0].hands.left.on"),
        (
            on("steering_wheel"),
            "the seat has no `steering_wheel` to carry it",
        ),
        (
            r#","hands":{"right":{"at":[0.0,9.0,0.0]}}"#.to_string(),
            "vehicle.seats[0].hands.right.at",
        ),
        (
            r#","steering_wheel":{"at":[0,0,0],"axis":[0,0,0]}"#.to_string(),
            "vehicle.seats[0].steering_wheel.axis",
        ),
        (
            r#","steering_wheel":{"at":[0,0,0],"axis":[0,0,1],"turn_deg":1441}"#.to_string(),
            "vehicle.seats[0].steering_wheel.turn_deg",
        ),
        (
            r#","steering_wheel":{"at":[0,0,0],"axis":[0,0,1],"node":"ring"}"#.to_string() + mount,
            "vehicle.seats[0].steering_wheel.node",
        ),
    ] {
        let e = check(read(&given)).unwrap_err();
        assert!(e.contains(says), "{given}: {e}");
    }
    for given in [
        r#","hands":{"up":{"at":[0,0,0]}}"#,
        r#","hands":{"left":{"at":[0,0,0],"on":"roof"}}"#,
        r#","hands":{"left":{}}"#,
        r#","steering_wheel":{"at":[0,0,0]}"#,
    ] {
        assert!(
            serde_json::from_str::<Component>(&text(given)).is_err(),
            "{given}"
        );
    }
}

/// A point a hand holds goes round with its part: on the cradle it is where the muzzle would
/// be, on the ring it only traverses, on the steering wheel it turns to the left as its driver
/// sees it, as far as an arm goes.
#[test]
fn a_hand_s_point_is_carried_by_its_part() {
    use crate::seat_hands::STEERING_HAND_TURN_DEG;
    let mount: crate::RingMount = serde_json::from_str(
        r#"{"ring":"r","cradle":"c","trunnion":[0.0,1.8,-0.4],"muzzle":[0.0,1.9,-1.6],"ring_axis":[0.0,1.5,0.1],"launcher":{}}"#,
    )
    .unwrap();
    let wheel: crate::SteeringWheel =
        serde_json::from_str(r#"{"at":[-0.4,0.9,-0.4],"axis":[0.0,0.0,3.0]}"#).unwrap();
    let near = |a: [f64; 3], b: [f64; 3]| {
        assert!(
            a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9),
            "{a:?} {b:?}"
        );
    };
    let hand = |at, on| crate::HandPoint { at, on };
    let parts = crate::HandParts {
        bearing_deg: 70.0,
        elevation_deg: 25.0,
        steering_deg: 30.0,
    };
    let now =
        |p: crate::HandPoint, parts: &crate::HandParts| p.now(Some(&mount), Some(&wheel), parts);
    near(
        now(hand(mount.muzzle, crate::HandCarrier::Cradle), &parts),
        mount.muzzle_at(70.0, 25.0),
    );
    near(
        now(hand([0.4, 1.5, 0.1], crate::HandCarrier::Ring), &parts),
        mount.on_ring(70.0, [0.4, 1.5, 0.1]),
    );
    near(
        now(hand([1.0, 2.0, 3.0], crate::HandCarrier::Vehicle), &parts),
        [1.0, 2.0, 3.0],
    );
    let rim = hand([-0.2, 0.9, -0.4], crate::HandCarrier::SteeringWheel);
    let (sin, cos) = 30f64.to_radians().psin_cos();
    near(now(rim, &parts), [-0.4 + 0.2 * cos, 0.9 + 0.2 * sin, -0.4]);
    let far = crate::HandParts {
        steering_deg: 500.0,
        ..parts
    };
    let (sin, cos) = STEERING_HAND_TURN_DEG.to_radians().psin_cos();
    near(now(rim, &far), [-0.4 + 0.2 * cos, 0.9 + 0.2 * sin, -0.4]);
    // A part the seat does not have, and a turn that is no number: at rest.
    near(rim.now(None, None, &parts), rim.at);
    let odd = crate::HandParts {
        steering_deg: f64::NAN,
        ..parts
    };
    near(now(rim, &odd), rim.at);
    assert_eq!(wheel.turned_deg(-45.0, 45.0), -360.0);
    assert_eq!(wheel.turned_deg(10.0, 0.0), 0.0);
}
