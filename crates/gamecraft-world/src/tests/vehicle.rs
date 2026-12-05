//! The vehicle component: its JSON, each number written only when it is not the default; the
//! checks of the component and of the entity that carries it (it needs a body); and an
//! entity that is not a body cannot be a vehicle.

use crate::limits::{VEHICLE_WHEELS_MAX, WHEEL_RADIUS_DEFAULT_M};
use crate::{Body, Component, EntityDraft, EntityId, Shape, Vehicle, Wheel, World};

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
            },
            Wheel::at([0.8, 0.0, 1.2]),
        ],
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
        (|wheel| wheel.stiffness = 3000.0, "stiffness"),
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
        wheel.stiffness = 2000.0;
        wheel.damping = 100.0;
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
