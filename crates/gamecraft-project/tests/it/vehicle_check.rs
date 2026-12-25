//! A vehicle's model checked against its component (`model_check::vehicle_check`,
//! `model.check` with `vehicle`): a good file, a wheel node missing, a seat socket unknown,
//! a stray wheel node told with the nearest valid name, a hub and a camera socket as notes,
//! a model without the vehicle's nodes still a model, a shape beyond the component's limits,
//! and a report of a plain model unchanged.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common::gltf::{Mesh, Model, Node};
use gamecraft_project::model_check::{self, ModelReport, VehicleShape};
use gamecraft_project::rig_check::Verdict;

fn shape(wheels: usize, seats: &[&str]) -> VehicleShape {
    VehicleShape {
        wheels,
        seats: seats.iter().map(|s| (*s).to_string()).collect(),
    }
}

/// A file of named nodes, each over the same unit cube, in the scene's order.
fn file(nodes: &[&str]) -> Vec<u8> {
    let nodes: Vec<Node> = nodes.iter().map(|name| Node::new(name, Some(0))).collect();
    let roots: Vec<usize> = (0..nodes.len()).collect();
    let model = Model::new(&[Mesh(1)], nodes, &roots);
    model.glb()
}

/// The conventions followed: four wheels over their hubs, two seats with a camera for the
/// driver, a collision node.
fn good() -> Vec<u8> {
    file(&[
        "chassis",
        "hub_0",
        "wheel_0",
        "hub_1",
        "wheel_1",
        "hub_2",
        "wheel_2",
        "hub_3",
        "wheel_3",
        "socket_seat_driver",
        "socket_seat_passenger",
        "socket_camera_driver",
        "chassis_collider",
    ])
}

fn check(bytes: &[u8], shape: &VehicleShape) -> ModelReport {
    model_check::check_as_vehicle(bytes, &|_: &str| None, None, shape, "car.glb")
}

fn said(report: &ModelReport) -> String {
    report
        .vehicle
        .as_ref()
        .map(|v| v.problems.join("\n"))
        .unwrap_or_default()
}

#[test]
fn a_good_vehicle_model_is_ok() {
    let bytes = good();
    let r = check(&bytes, &shape(4, &["driver", "passenger"]));
    assert_eq!(r.verdict, Verdict::Ok, "{}", said(&r));
    let v = r.vehicle.as_ref().unwrap();
    assert!(v.problems.is_empty(), "{:?}", v.problems);
    assert_eq!(v.wheels.len(), 4);
    for (i, w) in v.wheels.iter().enumerate() {
        assert_eq!(w.index, i);
        assert_eq!(w.wheel.as_deref(), Some(format!("wheel_{i}").as_str()));
        assert_eq!(w.hub.as_deref(), Some(format!("hub_{i}").as_str()));
    }
    assert_eq!(v.seats[0].seat.as_deref(), Some("socket_seat_driver"));
    assert_eq!(v.seats[0].camera.as_deref(), Some("socket_camera_driver"));
    assert_eq!(v.seats[1].seat.as_deref(), Some("socket_seat_passenger"));
    assert_eq!(v.seats[1].camera, None);
    assert_eq!(v.colliders, ["chassis_collider"]);
    // The passenger has no camera socket of its own: a note, nothing more.
    assert_eq!(v.notes.len(), 1, "{:?}", v.notes);
    assert!(v.notes[0].contains("passenger") && v.notes[0].contains("socket_camera_passenger"));
    // The JSON carries it.
    let json = r.to_json();
    assert_eq!(json["vehicle"]["wheels"][2]["wheel"], "wheel_2");
    assert_eq!(json["verdict"], "ok");
}

#[test]
fn a_wheel_node_missing_is_a_problem_naming_it() {
    let mut nodes = vec![
        "hub_0", "wheel_0", "hub_1", "wheel_1", "hub_2", "hub_3", "wheel_3",
    ];
    nodes.push("socket_seat_driver");
    let bytes = file(&nodes);
    let r = check(&bytes, &shape(4, &["driver"]));
    assert_eq!(r.verdict, Verdict::DrawnWithProblems);
    let problems = said(&r);
    assert!(
        problems.contains("car.glb has no node `wheel_2` for wheel 2 of the vehicle")
            && problems.contains("plain cylinder"),
        "{problems}"
    );
    assert!(!problems.contains("wheel 1"), "{problems}");
    let v = r.vehicle.as_ref().unwrap();
    assert_eq!(v.wheels[2].wheel, None);
    assert_eq!(v.wheels[2].hub.as_deref(), Some("hub_2"));
    assert_eq!(v.wheels[3].wheel.as_deref(), Some("wheel_3"));
    // The report's problems are the vehicle's, once each.
    assert_eq!(r.problems, v.problems);
}

#[test]
fn an_unknown_seat_socket_names_the_nearest() {
    let nodes = [
        "hub_0",
        "wheel_0",
        "socket_seat_driver",
        "socket_seat_gunner",
    ];
    let bytes = file(&nodes);
    let r = check(&bytes, &shape(1, &["driver", "passenger"]));
    let problems = said(&r);
    assert!(
        problems.contains(
            "car.glb has a seat socket `socket_seat_gunner`, which names no seat of this \
             vehicle (its seats: driver, passenger); the nearest is `socket_seat_driver`"
        ),
        "{problems}"
    );
    assert!(
        problems.contains(
            "has no socket `socket_seat_passenger` for the vehicle's seat \
                           `passenger`"
        ),
        "{problems}"
    );
    assert_eq!(r.verdict, Verdict::DrawnWithProblems);
    let v = r.vehicle.as_ref().unwrap();
    assert_eq!(v.seats[1].seat, None);
}

#[test]
fn a_seat_socket_missing_is_named_with_the_nearest_socket() {
    let nodes = ["hub_0", "wheel_0", "socket_head"];
    let bytes = file(&nodes);
    let r = check(&bytes, &shape(1, &["driver"]));
    let problems = said(&r);
    assert!(
        problems.contains(
            "car.glb has no socket `socket_seat_driver` for the vehicle's seat `driver`: add a \
             node of that name"
        ) && problems.contains("the nearest socket is `socket_head`"),
        "{problems}"
    );
    // With no socket at all, the sentence stands without a nearest.
    let bytes = file(&["hub_0", "wheel_0"]);
    let r = check(&bytes, &shape(1, &["driver"]));
    let problems = said(&r);
    assert!(
        problems.contains("for the vehicle's seat `driver`") && !problems.contains("nearest"),
        "{problems}"
    );
}

#[test]
fn a_stray_wheel_node_is_told_with_the_nearest_valid_name() {
    let nodes = [
        "hub_0", "wheel_0", "wheel_fl", "Wheel_1", "wheel_1", "wheel_4", "tyre_0",
    ];
    let bytes = file(&nodes);
    let r = check(&bytes, &shape(2, &[]));
    let problems = said(&r);
    assert!(
        problems.contains(
            "car.glb has a node `wheel_fl`, which is no wheel of this vehicle (a vehicle of 2 \
             wheels names them `wheel_0` to `wheel_1`, each over its `hub_<i>`); the nearest is \
             `wheel_0`"
        ),
        "{problems}"
    );
    assert!(
        problems.contains("node `Wheel_1`") && problems.contains("nearest is `wheel_1`"),
        "{problems}"
    );
    // A number the vehicle has no wheel for points at its last wheel.
    assert!(
        problems.contains("node `wheel_4`") && problems.contains("nearest is `wheel_1`"),
        "{problems}"
    );
    // `tyre_0` is nobody's business: the file's own node.
    assert!(!problems.contains("tyre_0"), "{problems}");
    assert_eq!(
        r.vehicle.as_ref().unwrap().wheels[1].wheel.as_deref(),
        Some("wheel_1")
    );
}

#[test]
fn a_hub_missing_is_a_note() {
    let bytes = file(&["wheel_0", "socket_seat_driver"]);
    let r = check(&bytes, &shape(1, &["driver"]));
    assert_eq!(r.verdict, Verdict::Ok, "{}", said(&r));
    let v = r.vehicle.as_ref().unwrap();
    assert_eq!(v.wheels[0].hub, None);
    assert!(
        v.notes
            .iter()
            .any(|n| n.contains("`wheel_0` has no `hub_0`: the wheel steers and spins as one")),
        "{:?}",
        v.notes
    );
    // No collision node: the body is the bounding box, said.
    assert!(
        v.notes.iter().any(|n| n.contains("no `*_collider` node")),
        "{:?}",
        v.notes
    );
    assert!(r.notes.iter().any(|n| n.contains("hub_0")), "{:?}", r.notes);
}

#[test]
fn a_model_without_the_vehicle_s_nodes_is_still_a_model() {
    let bytes = file(&["body", "seat"]);
    let vehicle = shape(1, &["driver"]);
    let r = check(&bytes, &vehicle);
    assert!(r.readable);
    assert_eq!(r.verdict, Verdict::DrawnWithProblems);
    assert_eq!(r.nodes.len(), 2);
    assert_eq!(r.vehicle.as_ref().unwrap().wheels[0].wheel, None);
    assert_eq!(said(&r).lines().count(), 2, "{}", said(&r));
    // On its own the same file is a plain model, and its report has nothing of a vehicle.
    let plain = model_check::check(&bytes, &|_: &str| None, None, "car.glb");
    assert_eq!(plain.verdict, Verdict::Ok);
    assert!(plain.vehicle.is_none());
    assert!(plain.to_json().get("vehicle").is_none());
    assert_eq!(plain.to_json()["verdict"], "ok");
}

#[test]
fn a_shape_beyond_the_component_s_limits_is_said_and_checked_as_far() {
    let bytes = good();
    let r = check(
        &bytes,
        &shape(
            33,
            &[
                "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q",
            ],
        ),
    );
    let problems = said(&r);
    assert!(
        problems.contains("`vehicle` lists 33 wheels; a vehicle has at most 32"),
        "{problems}"
    );
    assert!(
        problems.contains("`vehicle` lists 17 seats; a vehicle has at most 16"),
        "{problems}"
    );
    let v = r.vehicle.as_ref().unwrap();
    assert_eq!(v.wheels.len(), 32);
    assert_eq!(v.seats.len(), 16);
    assert_eq!(r.verdict, Verdict::DrawnWithProblems);
}

#[test]
fn an_empty_shape_and_a_hostile_file_are_sentences() {
    // No wheels and no seats: anything that looks like a wheel's is said, nothing else.
    let bytes = file(&["wheel_0", "socket_seat_driver"]);
    let r = check(&bytes, &shape(0, &[]));
    let problems = said(&r);
    assert!(
        problems.contains(
            "has a node `wheel_0`, which looks like a wheel's: the vehicle has no wheels"
        ),
        "{problems}"
    );
    assert!(
        problems.contains("has a seat socket `socket_seat_driver`, which names no seat of this vehicle (the vehicle has no seats)"),
        "{problems}"
    );
    // A file that cannot be read: refused, as for any model, and nothing of a vehicle.
    let r = model_check::check_as_vehicle(
        &bytes[..bytes.len() / 3],
        &|_: &str| None,
        None,
        &shape(1, &[]),
        "car.glb",
    );
    assert_eq!(r.verdict, Verdict::Refused);
    assert!(!r.readable && r.vehicle.is_none());
}

/// A wheel whose levels of detail are nodes of their own (request 120): `wheel_0_LOD0` is a
/// level of `wheel_0`, not a misnamed wheel; a level of a name that is no wheel still is one.
#[test]
fn a_level_of_a_wheel_is_that_wheel() {
    let bytes = file(&[
        "hub_0",
        "wheel_0",
        "wheel_0_LOD0",
        "wheel_0_LOD1",
        "hub_1_LOD0",
        "hub_1_LOD1",
        "wheel_1_LOD0",
        "wheel_1_LOD1",
        "wheel_fl_LOD0",
        "wheel_7_LOD0",
    ]);
    let r = check(&bytes, &shape(2, &[]));
    let v = r.vehicle.as_ref().unwrap();
    // The picture draws a wheel whose levels alone carry its name.
    assert_eq!(v.wheels[1].wheel.as_deref(), Some("wheel_1_LOD0"));
    assert_eq!(v.wheels[1].hub.as_deref(), Some("hub_1_LOD0"));
    assert_eq!(v.wheels[0].wheel.as_deref(), Some("wheel_0"));
    assert_eq!(v.problems.len(), 2, "{:?}", v.problems);
    let problems = said(&r);
    assert!(
        problems.contains("a node `wheel_fl_LOD0`, which is no wheel")
            && problems.contains("the nearest is `wheel_0`"),
        "{problems}"
    );
    assert!(
        problems.contains("a node `wheel_7_LOD0`, which is no wheel")
            && problems.contains("the nearest is `wheel_1`"),
        "{problems}"
    );
}

/// What hangs under a wheel is drawn with it, at every depth: nothing to say of a rim with
/// levels of its own. A node there that no level draws is named, with its wheel and why; a
/// collision node is drawn nowhere by its name and is not.
#[test]
fn a_node_under_a_wheel_that_is_never_drawn_is_named() {
    let mut wheel = Node::new("wheel_0", None);
    wheel.children = vec![1, 2, 3, 6, 9];
    let mut rim = Node::new("rim", None);
    rim.children = vec![4, 5];
    // The bolts hang under the tyre's finest level: its coarser levels are never reached.
    let mut fine = Node::new("wheel_0_LOD0", Some(0));
    fine.children = vec![7, 8];
    let model = |extra: bool| {
        let mut nodes = vec![
            wheel.clone(),
            fine.clone(),
            Node::new("wheel_0_LOD1", Some(0)),
            rim.clone(),
            Node::new("rim_LOD0", Some(0)),
            Node::new("rim_LOD1", Some(0)),
            Node::new("wheel_collider", Some(0)),
            Node::new("bolts_LOD0", Some(0)),
            Node::new("bolts_LOD1", Some(0)),
            Node::new("valve", Some(0)),
        ];
        if !extra {
            nodes[1].children.clear();
        }
        Model::new(&[Mesh(1)], nodes, &[0]).glb()
    };
    let r = check(&model(false), &shape(1, &[]));
    assert_eq!(said(&r), "");
    let r = check(&model(true), &shape(1, &[]));
    assert_eq!(r.verdict, Verdict::DrawnWithProblems);
    let problems = said(&r);
    assert_eq!(problems.lines().count(), 1, "{problems}");
    assert!(
        problems.contains("car.glb: `bolts_LOD1` under `wheel_0` is drawn at no level")
            && problems.contains("`wheel_0_LOD0`"),
        "{problems}"
    );
}
