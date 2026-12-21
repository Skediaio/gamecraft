//! The joint component: its JSON, each kind's fields written only when set; the checks of the
//! component, of the entity that carries it and of the world it names another entity of; and
//! an entity's removal takes the joints to it along.

use crate::joint::{Distance, Fixed, Prismatic, Revolute, Spherical};
use crate::{Body, Component, EntityDraft, EntityId, Joint, JointKind, JointMotor, Shape, World};

fn shape() -> Component {
    Component::Shape(Shape::default())
}

fn body() -> Component {
    Component::Body(Body::default())
}

/// A world with a crate that is a body, and a frame that is a body.
fn two_bodies() -> (World, EntityId, EntityId) {
    let mut w = World::new("w", 1);
    let door = w
        .add_entity(EntityDraft {
            name: "Door".into(),
            position: [1.0, 0.0, 0.0],
            components: vec![shape(), body()],
            ..EntityDraft::default()
        })
        .unwrap();
    let frame = w
        .add_entity(EntityDraft {
            name: "Frame".into(),
            position: [2.0, 0.0, 0.0],
            components: vec![shape(), body()],
            ..EntityDraft::default()
        })
        .unwrap();
    (w, door, frame)
}

/// A hinge to `other` (the world when left out) with a limit of a quarter turn.
fn hinge(other: Option<EntityId>) -> Joint {
    Joint {
        other,
        ..Joint::to_world(JointKind::Revolute(Revolute {
            axis: [0.0, 1.0, 0.0],
            limits_deg: Some([0.0, 90.0]),
            motor: None,
            actuator: None,
        }))
    }
}

#[test]
fn a_joint_is_read_and_written_like_every_component() {
    assert_eq!(
        Component::Joint(Joint::to_world(JointKind::Fixed(Fixed {}))).kind(),
        "joint"
    );
    // The base is left out of the text; the two sides are written, `null` for the world: a
    // fixed joint to the world, at the base.
    let json = serde_json::to_string(&Component::Joint(Joint::to_world(JointKind::Fixed(
        Fixed {},
    ))))
    .unwrap();
    assert_eq!(
        json,
        r#"{"type":"joint","kind":"fixed","other":null,"other_anchor":null}"#
    );
    // Each kind with its own numbers.
    let cases: [(Component, &str); 5] = [
        (
            Component::Joint(Joint {
                anchor: [0.0, 1.0, 0.0],
                ..Joint::to_entity(
                    JointKind::Revolute(Revolute {
                        axis: [0.0, 1.0, 0.0],
                        limits_deg: Some([-15.0, 90.0]),
                        motor: Some(JointMotor {
                            target_dps: 45.0,
                            max_torque_nm: 20.0,
                        }),
                        actuator: None,
                    }),
                    EntityId(7),
                )
            }),
            r#"{"type":"joint","kind":"revolute","axis":[0.0,1.0,0.0],"limits_deg":[-15.0,90.0],"motor":{"target_dps":45.0,"max_torque_nm":20.0},"other":7,"anchor":[0.0,1.0,0.0],"other_anchor":null}"#,
        ),
        (
            Component::Joint(Joint::to_world(JointKind::Prismatic(Prismatic {
                axis: [0.0, 0.0, -1.0],
                limits_m: Some([0.0, 0.6]),
                actuator: None,
            }))),
            r#"{"type":"joint","kind":"prismatic","axis":[0.0,0.0,-1.0],"limits_m":[0.0,0.6],"other":null,"other_anchor":null}"#,
        ),
        (
            Component::Joint(Joint::to_world(JointKind::Spherical(Spherical {
                cone_deg: Some(30.0),
                axis: Some([0.0, 1.0, 0.0]),
            }))),
            r#"{"type":"joint","kind":"spherical","cone_deg":30.0,"axis":[0.0,1.0,0.0],"other":null,"other_anchor":null}"#,
        ),
        (
            Component::Joint(Joint::to_world(JointKind::Distance(Distance {
                min_m: Some(1.0),
                max_m: 2.5,
            }))),
            r#"{"type":"joint","kind":"distance","min_m":1.0,"max_m":2.5,"other":null,"other_anchor":null}"#,
        ),
        (
            Component::Joint(Joint {
                other_anchor: Some([0.0, 2.0, 0.0]),
                ..Joint::to_world(JointKind::Distance(Distance {
                    min_m: None,
                    max_m: 2.0,
                }))
            }),
            r#"{"type":"joint","kind":"distance","max_m":2.0,"other":null,"other_anchor":[0.0,2.0,0.0]}"#,
        ),
    ];
    for (component, text) in cases {
        assert_eq!(serde_json::to_string(&component).unwrap(), text);
        assert_eq!(
            serde_json::from_str::<Component>(text).unwrap(),
            component,
            "{text}"
        );
    }
    // The kinds, by name.
    for (name, kind) in [
        ("fixed", JointKind::NAMES[0]),
        ("revolute", JointKind::NAMES[1]),
        ("prismatic", JointKind::NAMES[2]),
        ("spherical", JointKind::NAMES[3]),
        ("distance", JointKind::NAMES[4]),
    ] {
        assert_eq!(kind, name);
    }
    // Unknown kinds, unknown fields and wrong types are refused.
    for bad in [
        r#"{"type":"joint","kind":"weld"}"#,
        r#"{"type":"joint","kind":"revolute","axis":[0,1,0],"limit_deg":[0,90]}"#,
        r#"{"type":"joint","kind":"fixed","axis":[0,1,0]}"#,
        r#"{"type":"joint","kind":"revolute","axis":[0,1,0],"other":"Door"}"#,
        r#"{"type":"joint","kind":"distance"}"#,
        r#"{"type":"joint","kind":"prismatic","axis":[0,"up",0]}"#,
    ] {
        let e = serde_json::from_str::<Component>(bad).unwrap_err();
        assert!(
            e.to_string().contains("unknown")
                || e.to_string().contains("invalid type")
                || e.to_string().contains("missing field"),
            "{bad}: {e}"
        );
    }
}

#[test]
fn bad_values_name_the_field_and_the_nearest_valid_one() {
    let (w, _, frame) = two_bodies();
    let base = w.clone();
    let check = |joint: Joint| -> String {
        let mut w = base.clone();
        w.entity_mut(EntityId(1))
            .unwrap()
            .set_component(Component::Joint(joint));
        w.validate().unwrap_err().to_string()
    };
    // An axis that is not a unit vector: the nearest one is named.
    let e = check(Joint::to_world(JointKind::Revolute(Revolute {
        axis: [0.0, 2.0, 0.0],
        limits_deg: None,
        motor: None,
        actuator: None,
    })));
    assert!(e.contains("joint.axis") && e.contains("[0, 1, 0]"), "{e}");
    let e = check(Joint::to_world(JointKind::Prismatic(Prismatic {
        axis: [0.0, 0.0, 0.0],
        limits_m: None,
        actuator: None,
    })));
    assert!(
        e.contains("joint.axis") && e.contains("this one is 0 long"),
        "{e}"
    );
    let e = check(Joint::to_world(JointKind::Prismatic(Prismatic {
        axis: [f64::NAN, 0.0, 1.0],
        limits_m: None,
        actuator: None,
    })));
    assert!(e.contains("joint.axis[0]"), "{e}");
    // Limits: out of range, the wrong way round, wider than a turn.
    for (limits, needle) in [
        ([-361.0, 0.0], "joint.limits_deg[0]"),
        ([0.0, 361.0], "joint.limits_deg[1]"),
        ([90.0, 0.0], "joint.limits_deg[1]"),
        ([-200.0, 200.0], "joint.limits_deg"),
        ([f64::NAN, 1.0], "joint.limits_deg[0]"),
    ] {
        let e = check(Joint::to_world(JointKind::Revolute(Revolute {
            axis: [0.0, 1.0, 0.0],
            limits_deg: Some(limits),
            motor: None,
            actuator: None,
        })));
        assert!(e.contains(needle), "{limits:?}: {e}");
    }
    let e = check(Joint::to_world(JointKind::Prismatic(Prismatic {
        axis: [0.0, 1.0, 0.0],
        limits_m: Some([0.5, 0.5]),
        actuator: None,
    })));
    assert!(e.contains("joint.limits_m[1]"), "{e}");
    // A motor: the speed and the torque within their ranges.
    for motor in [
        JointMotor {
            target_dps: 2701.0,
            max_torque_nm: 10.0,
        },
        JointMotor {
            target_dps: 10.0,
            max_torque_nm: 0.0,
        },
        JointMotor {
            target_dps: 10.0,
            max_torque_nm: f64::INFINITY,
        },
    ] {
        let e = check(Joint::to_world(JointKind::Revolute(Revolute {
            axis: [0.0, 1.0, 0.0],
            limits_deg: None,
            motor: Some(motor),
            actuator: None,
        })));
        assert!(
            e.contains("joint.motor.target_dps") || e.contains("joint.motor.max_torque_nm"),
            "{motor:?}: {e}"
        );
    }
    // A cone and its axis go together; the cone is 0 to a half turn.
    let e = check(Joint::to_world(JointKind::Spherical(Spherical {
        cone_deg: Some(181.0),
        axis: None,
    })));
    assert!(e.contains("joint.cone_deg"), "{e}");
    let e = check(Joint::to_world(JointKind::Spherical(Spherical {
        cone_deg: None,
        axis: Some([0.0, 1.0, 0.0]),
    })));
    assert!(e.contains("joint.axis") && e.contains("cone_deg"), "{e}");
    // A rope: a most length above 0, a least one between 0 and the most.
    let e = check(Joint::to_world(JointKind::Distance(Distance {
        min_m: None,
        max_m: 0.0,
    })));
    assert!(e.contains("joint.max_m"), "{e}");
    let e = check(Joint::to_world(JointKind::Distance(Distance {
        min_m: Some(3.0),
        max_m: 2.0,
    })));
    assert!(e.contains("joint.min_m"), "{e}");
    // The anchors: metres within the world.
    let e = check(Joint {
        anchor: [0.0, 1.0e7, 0.0],
        ..Joint::to_world(JointKind::Fixed(Fixed {}))
    });
    assert!(e.contains("joint.anchor[1]"), "{e}");
    let e = check(Joint {
        other_anchor: Some([0.0, f64::NAN, 0.0]),
        ..Joint::to_world(JointKind::Fixed(Fixed {}))
    });
    assert!(e.contains("joint.other_anchor[1]"), "{e}");
    // The edges are accepted.
    for joint in [
        Joint::to_world(JointKind::Revolute(Revolute {
            axis: [0.0, 0.0, 1.0],
            limits_deg: Some([-180.0, 180.0]),
            motor: Some(JointMotor {
                target_dps: -2700.0,
                max_torque_nm: 1.0e9,
            }),
            actuator: None,
        })),
        Joint::to_world(JointKind::Spherical(Spherical {
            cone_deg: Some(0.0),
            axis: None,
        })),
        Joint::to_world(JointKind::Distance(Distance {
            min_m: Some(0.0),
            max_m: 2.0,
        })),
        hinge(Some(frame)),
    ] {
        let mut w = base.clone();
        w.entity_mut(EntityId(1))
            .unwrap()
            .set_component(Component::Joint(joint));
        w.validate().unwrap();
    }
}

#[test]
fn a_joint_needs_a_body_on_its_entity_and_on_the_one_it_names() {
    // Without a body on its own entity.
    let mut w = World::new("w", 1);
    let e = w
        .add_entity(EntityDraft {
            name: "Ghost".into(),
            position: [0.0; 3],
            components: vec![
                shape(),
                Component::Joint(Joint::to_world(JointKind::Fixed(Fixed {}))),
            ],
            ..EntityDraft::default()
        })
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("components.joint") && e.contains("`body`"),
        "{e}"
    );
    // To an entity that is not in the world.
    let (mut w, door, _) = two_bodies();
    w.entity_mut(door)
        .unwrap()
        .set_component(Component::Joint(hinge(Some(EntityId(99)))));
    let e = w.validate().unwrap_err().to_string();
    assert!(
        e.contains("joint.other") && e.contains("99") && e.contains("no entity"),
        "{e}"
    );
    // To an entity without a body.
    let (mut w, door, _) = two_bodies();
    let wall = w
        .add_entity(EntityDraft {
            name: "Wall".into(),
            position: [4.0, 0.0, 0.0],
            components: vec![shape()],
            ..EntityDraft::default()
        })
        .unwrap();
    w.entity_mut(door)
        .unwrap()
        .set_component(Component::Joint(hinge(Some(wall))));
    let e = w.validate().unwrap_err().to_string();
    assert!(
        e.contains("joint.other") && e.contains("no `body` component"),
        "{e}"
    );
    // To itself.
    let (mut w, door, _) = two_bodies();
    w.entity_mut(door)
        .unwrap()
        .set_component(Component::Joint(hinge(Some(door))));
    let e = w.validate().unwrap_err().to_string();
    assert!(e.contains("joint.other") && e.contains("itself"), "{e}");
    // A change is checked as a change: the body the joint names goes, and the joint is the
    // one that is refused, naming the command's way out.
    let (mut w, door, frame) = two_bodies();
    w.entity_mut(door)
        .unwrap()
        .set_component(Component::Joint(hinge(Some(frame))));
    w.validate().unwrap();
    let mut after = w.clone();
    after.entity_mut(frame).unwrap().remove_component("body");
    let e = after.validate_change(&w).unwrap_err().to_string();
    assert!(e.contains("joint.other") && e.contains("body.add"), "{e}");
}

#[test]
fn removing_an_entity_takes_the_joints_to_it_along() {
    let (mut w, door, frame) = two_bodies();
    w.entity_mut(door)
        .unwrap()
        .set_component(Component::Joint(hinge(Some(frame))));
    w.validate().unwrap();
    // The frame goes: the door's joint goes with it, and the world is valid.
    w.remove_entity(frame);
    assert!(w.entity(door).unwrap().joint().is_none());
    w.validate().unwrap();
    // Its own joint goes with the entity; one to the world stays.
    let (mut w, door, _) = two_bodies();
    w.entity_mut(door)
        .unwrap()
        .set_component(Component::Joint(hinge(None)));
    w.validate().unwrap();
    w.remove_entity(door);
    assert!(w.entity(door).is_none());
    w.validate().unwrap();
    // Many at once.
    let (mut w, door, frame) = two_bodies();
    w.entity_mut(door)
        .unwrap()
        .set_component(Component::Joint(hinge(Some(frame))));
    w.remove_entities(&[frame]);
    assert!(w.entity(door).unwrap().joint().is_none());
    w.validate().unwrap();
}

#[test]
fn an_actuator_ramps_to_its_speed_in_half_a_second_unless_it_is_given_an_acceleration() {
    use crate::joint::{Actuator, LinearActuator, RotaryActuator};
    use crate::limits::{
        ACTUATOR_RAMP_S, JOINT_ACTUATOR_ACCEL_MAX_DPS2, JOINT_ACTUATOR_ACCEL_MAX_MPS2,
    };
    // Left out, it reaches its speed in half a second: twice its speed, in degrees (metres)
    // per second squared.
    let ramped = RotaryActuator {
        speed_dps: 30.0,
        max_torque_nm: 6000.0,
        accel_dps2: None,
    };
    assert!((ACTUATOR_RAMP_S - 0.5).abs() < 1e-9);
    assert_eq!(ramped.accel(), 60.0);
    assert_eq!(Actuator::Rotary(ramped).accel(), 60.0);
    let given = RotaryActuator {
        accel_dps2: Some(20.0),
        ..ramped
    };
    assert_eq!(given.accel(), 20.0);
    let slider = LinearActuator {
        speed_mps: 0.5,
        max_force_n: 2000.0,
        accel_mps2: None,
    };
    assert_eq!(slider.accel(), 1.0);
    assert_eq!(
        Actuator::Linear(LinearActuator {
            accel_mps2: Some(0.25),
            ..slider
        })
        .accel(),
        0.25
    );
    // Written only when it is set, and read back from either.
    let plain = r#"{"speed_dps":30.0,"max_torque_nm":6000.0}"#;
    assert_eq!(serde_json::to_string(&ramped).unwrap(), plain);
    assert_eq!(
        serde_json::from_str::<RotaryActuator>(plain).unwrap(),
        ramped
    );
    let set = r#"{"speed_dps":30.0,"max_torque_nm":6000.0,"accel_dps2":20.0}"#;
    assert_eq!(serde_json::to_string(&given).unwrap(), set);
    assert_eq!(serde_json::from_str::<RotaryActuator>(set).unwrap(), given);
    assert_eq!(
        serde_json::to_string(&Actuator::Linear(LinearActuator {
            accel_mps2: Some(0.25),
            ..slider
        }))
        .unwrap(),
        r#"{"speed_mps":0.5,"max_force_n":2000.0,"accel_mps2":0.25}"#
    );
    // The acceleration's field is the kind's own.
    let e = serde_json::from_str::<RotaryActuator>(
        r#"{"speed_dps":30.0,"max_torque_nm":6000.0,"accel_mps2":20}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("unknown field") && e.contains("accel_mps2"),
        "{e}"
    );
    // Out of range: the field is named, with what it must be.
    let (mut w, _, _) = two_bodies();
    for (accelerations, needle, rule) in [
        (Some(0.0), "joint.actuator.accel_dps2", "above 0"),
        (Some(-60.0), "joint.actuator.accel_dps2", "above 0"),
        (Some(f64::NAN), "joint.actuator.accel_dps2", "above 0"),
        (
            Some(JOINT_ACTUATOR_ACCEL_MAX_DPS2 * 1.01),
            "joint.actuator.accel_dps2",
            "at most",
        ),
    ] {
        w.entity_mut(EntityId(1))
            .unwrap()
            .set_component(Component::Joint(Joint::to_world(JointKind::Revolute(
                Revolute {
                    axis: [0.0, 0.0, 1.0],
                    limits_deg: None,
                    motor: None,
                    actuator: accelerations.map(|accel_dps2| RotaryActuator {
                        speed_dps: 30.0,
                        max_torque_nm: 6000.0,
                        accel_dps2: Some(accel_dps2),
                    }),
                },
            ))));
        let e = w.validate().unwrap_err().to_string();
        assert!(
            e.contains(needle) && e.contains(rule),
            "{accelerations:?}: {e}"
        );
    }
    // The top of the range is the edge, and is taken: its speed in a tick.
    w.entity_mut(EntityId(1))
        .unwrap()
        .set_component(Component::Joint(Joint::to_world(JointKind::Revolute(
            Revolute {
                axis: [0.0, 0.0, 1.0],
                limits_deg: None,
                motor: None,
                actuator: Some(RotaryActuator {
                    accel_dps2: Some(JOINT_ACTUATOR_ACCEL_MAX_DPS2),
                    ..ramped
                }),
            },
        ))));
    w.validate().unwrap();
    // A slider's, likewise.
    w.entity_mut(EntityId(1))
        .unwrap()
        .set_component(Component::Joint(Joint::to_world(JointKind::Prismatic(
            Prismatic {
                axis: [0.0, 1.0, 0.0],
                limits_m: None,
                actuator: Some(LinearActuator {
                    speed_mps: 0.5,
                    max_force_n: 2000.0,
                    accel_mps2: Some(JOINT_ACTUATOR_ACCEL_MAX_MPS2 + 1.0),
                }),
            },
        ))));
    let e = w.validate().unwrap_err().to_string();
    assert!(
        e.contains("joint.actuator.accel_mps2") && e.contains("at most"),
        "{e}"
    );
    w.entity_mut(EntityId(1))
        .unwrap()
        .set_component(Component::Joint(Joint::to_world(JointKind::Prismatic(
            Prismatic {
                axis: [0.0, 1.0, 0.0],
                limits_m: None,
                actuator: Some(LinearActuator {
                    accel_mps2: Some(JOINT_ACTUATOR_ACCEL_MAX_MPS2),
                    ..slider
                }),
            },
        ))));
    w.validate().unwrap();
}
