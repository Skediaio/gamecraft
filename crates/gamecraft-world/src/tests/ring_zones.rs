//! A zone that hangs under the node of a mount (`VehicleZone::on`, `docs/design/physics.md`,
//! *Vehicle damage*): `on` names the `ring` or the `cradle` of a seat's mount and nothing
//! else, written only when given; it is refused on a tyre, on a node no mount names, on a
//! vehicle without a mount and where two mounts name the same node; and a change that takes
//! the mount away from a zone that hangs under it is refused, so the zone never points at
//! nothing.

use crate::{
    Body, Component, EntityDraft, RingMount, Seat, Shape, Vehicle, VehicleZone, Wheel, World,
};
use serde_json::json;

/// A ring mount over the roof: its nodes are `ring` and `cradle` unless `nodes` says else.
fn mount(nodes: Option<(&str, &str)>) -> RingMount {
    let (ring, cradle) = nodes.unwrap_or(("ring", "cradle"));
    serde_json::from_value(json!({
        "ring": ring, "cradle": cradle,
        "trunnion": [0.0, 1.1, 0.2], "muzzle": [0.0, 1.2, -0.8],
        "launcher": {"muzzle_velocity_mps": 800.0, "magazine": 100}
    }))
    .unwrap()
}

/// A gunner's seat with `mount` (`None`: a seat without one).
fn seat(id: &str, mount: Option<RingMount>) -> Seat {
    serde_json::from_value(json!({
        "id": id, "role": "gunner", "position": [0.4, 0.1, 0.2], "exit": [1.6, 0.0, 0.2],
        "mount": mount,
    }))
    .unwrap()
}

/// A car of four wheels with the given `seats` and `zones`.
fn car(seats: Vec<Seat>, zones: Vec<VehicleZone>) -> Vehicle {
    Vehicle {
        wheels: vec![
            Wheel::at([-0.8, 0.0, -1.3]),
            Wheel::at([0.8, 0.0, -1.3]),
            Wheel::at([-0.8, 0.0, 1.3]),
            Wheel::at([0.8, 0.0, 1.3]),
        ],
        seats,
        zones,
        ..Vehicle::default()
    }
}

/// A world with the car `vehicle` makes; the refusal of adding or validating it, as a
/// sentence (empty when it stands).
fn refused(vehicle: Vehicle) -> String {
    let mut w = World::new("w", 1);
    if let Err(e) = w.add_entity(EntityDraft {
        name: "Car".into(),
        position: [0.0, 0.66, 0.0],
        components: vec![
            Component::Shape(Shape::default()),
            Component::Body(Body::default()),
            Component::Vehicle(vehicle),
        ],
        ..EntityDraft::default()
    }) {
        return e.to_string();
    }
    w.validate()
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default()
}

/// The shield of the tests: a plate ahead of the gun, as the model rests, under `on`'s node
/// where `on` says one.
fn shield(name: &str, on: Option<&str>) -> VehicleZone {
    let mut zone = serde_json::to_value(VehicleZone::boxed(
        name,
        [0.0, 1.25, -0.55],
        [1.0, 0.6, 0.04],
    ))
    .unwrap();
    if let Some(on) = on {
        zone["on"] = json!(on);
    }
    serde_json::from_value(zone).unwrap()
}

/// The receiver of the tests: the gun's own box, a node zone under the cradle's node.
fn receiver(on: &str) -> VehicleZone {
    let mut zone = serde_json::to_value(VehicleZone::of_node("receiver", "cradle")).unwrap();
    zone["on"] = json!(on);
    serde_json::from_value(zone).unwrap()
}

#[test]
fn on_is_written_only_when_given_and_reads_back() {
    let zone = shield("shield", Some("ring"));
    let text = serde_json::to_value(&zone).unwrap();
    assert_eq!(text["on"], json!("ring"));
    let plain = shield("shield", None);
    let text = serde_json::to_value(&plain).unwrap();
    assert!(
        text.get("on").is_none(),
        "not written when left out: {text}"
    );
    // A node zone hangs under the cradle too.
    let receiver = receiver("cradle");
    assert_eq!(receiver.node.as_deref(), Some("cradle"));
    assert_eq!(
        serde_json::to_value(&receiver).unwrap()["on"],
        json!("cradle")
    );
}

#[test]
fn a_zone_hangs_under_the_ring_or_the_cradle_of_a_seat_s_mount_and_nothing_else() {
    let gunner = || seat("gunner", Some(mount(None)));
    // Under the ring or under the cradle of the gunner's mount: accepted, each by a box and
    // by a node.
    for on in ["ring", "cradle"] {
        for zone in [shield("shield", Some(on)), receiver(on)] {
            assert_eq!(refused(car(vec![gunner()], vec![zone])), "", "on {on}");
        }
    }
    // A node of the model no mount names.
    let said = refused(car(vec![gunner()], vec![shield("shield", Some("turret"))]));
    assert!(said.contains("zones[0].on"), "{said}");
    assert!(said.contains("\"turret\""), "{said}");
    assert!(
        said.contains("\"ring\"") && said.contains("\"cradle\""),
        "{said}"
    );
    assert!(said.contains("gunner"), "it names the seat: {said}");
    // A vehicle without any mount.
    let said = refused(car(
        vec![seat("gunner", None)],
        vec![shield("shield", Some("ring"))],
    ));
    assert!(
        said.contains("zones[0].on") && said.contains("no seat with a mount"),
        "{said}"
    );
    let said = refused(car(Vec::new(), vec![shield("shield", Some("ring"))]));
    assert!(said.contains("no seat with a mount"), "{said}");
    // Empty.
    let said = refused(car(vec![gunner()], vec![shield("shield", Some(""))]));
    assert!(said.contains("zones[0].on"), "{said}");
    // A tyre does not hang under a mount.
    let tyre: VehicleZone =
        serde_json::from_value(json!({"name": "fl", "wheel": 0, "on": "ring"})).unwrap();
    let said = refused(car(vec![gunner()], vec![tyre]));
    assert!(
        said.contains("zones[0].on") && said.contains("tyre"),
        "{said}"
    );
    // Two seats' mounts with the same node names: the zone cannot say which.
    let said = refused(car(
        vec![gunner(), seat("loader", Some(mount(None)))],
        vec![shield("shield", Some("ring"))],
    ));
    assert!(said.contains("zones[0].on"), "{said}");
    assert!(
        said.contains("\"gunner\"") && said.contains("\"loader\""),
        "{said}"
    );
    assert!(said.contains("two seats"), "{said}");
    // The second mount's own names are found.
    assert_eq!(
        refused(car(
            vec![
                gunner(),
                seat("loader", Some(mount(Some(("ring_b", "cradle_b")))))
            ],
            vec![
                shield("shield", Some("ring")),
                shield("shield_b", Some("cradle_b"))
            ],
        )),
        ""
    );
}

#[test]
fn a_change_that_takes_the_mount_away_from_a_zone_is_refused() {
    let mut w = World::new("w", 1);
    let car_id = w
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, 0.66, 0.0],
            components: vec![
                Component::Shape(Shape::default()),
                Component::Body(Body::default()),
                Component::Vehicle(car(
                    vec![seat("gunner", Some(mount(None)))],
                    vec![shield("shield", Some("ring"))],
                )),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    w.validate().unwrap();
    let before = w.clone();
    // The mount goes (the seat stays, without it): the zone hangs under nothing.
    let taken = {
        let mut vehicle = w.entity(car_id).unwrap().vehicle().unwrap().clone();
        vehicle.seats = vec![seat("gunner", None)];
        vehicle
    };
    w.entity_mut(car_id)
        .unwrap()
        .set_component(Component::Vehicle(taken));
    let said = w
        .validate()
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(said.contains("zones[0].on"), "{said}");
    assert!(said.contains("no seat with a mount"), "{said}");
    let said = w
        .validate_change(&before)
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(said.contains("zones[0].on"), "a change sees it too: {said}");
    // The mount back: fine again.
    let mut kept = w.entity(car_id).unwrap().vehicle().unwrap().clone();
    kept.seats = vec![seat("gunner", Some(mount(None)))];
    w.entity_mut(car_id)
        .unwrap()
        .set_component(Component::Vehicle(kept));
    w.validate().unwrap();
}
