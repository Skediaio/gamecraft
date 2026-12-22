//! The door component: its JSON, each number written only when it is not the default; the
//! checks of the component and of the entity that carries it (it needs a solid box, and
//! neither a body nor a joint); where the panel stands at an angle of its swing, on either
//! hinge, turned as its entity is; whom the sweep of a closing panel meets; the key, an item
//! that is checked as a joint's other body is; and that `door` is no kind for a `nav_link` or
//! for `character.can`.

use crate::limits::{
    DOOR_CLOSE_AFTER_S_MAX, DOOR_CLOSE_AFTER_S_MIN, DOOR_OPEN_S_MAX, DOOR_SWING_MAX_DEG,
};
use crate::{
    Body, Character, Component, Disc, Door, EntityDraft, EntityId, Hinge, Item, Joint, JointKind,
    Shape, ShapeKind, World, scenario::When, sweep_meets,
};
use serde_json::json;

fn panel() -> Component {
    Component::Shape(Shape {
        kind: ShapeKind::Box,
        size: [0.9, 2.0, 0.04],
        solid: true,
        ..Shape::default()
    })
}

/// A door of the default door, closed, at the origin, facing -z (north).
fn door_entity(door: Door) -> EntityDraft {
    EntityDraft {
        name: "Door".into(),
        components: vec![panel(), Component::Door(door)],
        ..EntityDraft::default()
    }
}

fn world_with(door: Door) -> (World, EntityId) {
    let mut w = World::new("w", 1);
    let id = w.add_entity(door_entity(door)).unwrap();
    (w, id)
}

/// A revolute hinge to the world.
fn joint() -> Joint {
    Joint::to_world(JointKind::Revolute(crate::joint::Revolute {
        axis: [0.0, 1.0, 0.0],
        limits_deg: Some([0.0, 90.0]),
        motor: None,
        actuator: None,
    }))
}

/// The whole world checked.
fn check(w: &World) -> Result<(), crate::WorldError> {
    w.validate()
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
}

#[test]
fn a_door_is_read_and_written_like_every_component() {
    assert_eq!(Component::Door(Door::new()).kind(), "door");
    assert!(Component::KINDS.contains(&"door"));
    assert_eq!(Component::KINDS.len(), 42);
    // Everything as it comes: the type alone.
    assert_eq!(
        serde_json::to_string(&Component::Door(Door::new())).unwrap(),
        r#"{"type":"door"}"#
    );
    // Each field given: written in a stable order, the flags only when true.
    let door = Door {
        open: true,
        locked: true,
        open_s: 0.5,
        swing_deg: -100.0,
        hinge: Hinge::Right,
        key: Some(EntityId(7)),
        close_after_s: Some(2.5),
    };
    assert_eq!(
        serde_json::to_string(&Component::Door(door)).unwrap(),
        r#"{"type":"door","open":true,"locked":true,"open_s":0.5,"swing_deg":-100.0,"hinge":"right","key":7,"close_after_s":2.5}"#
    );
    // Read back from that text and from the short form, as a component.
    let Component::Door(read) = serde_json::from_str(
        r#"{"type":"door","open":true,"open_s":0.5,"swing_deg":-100.0,"hinge":"right","key":7}"#,
    )
    .unwrap() else {
        panic!("a door");
    };
    assert_eq!(
        read,
        Door {
            locked: false,
            close_after_s: None,
            ..door
        }
    );
    let Component::Door(short) = serde_json::from_str(r#"{"type":"door"}"#).unwrap() else {
        panic!("a door");
    };
    assert_eq!(short, Door::new());
    // An unknown field is refused, naming it.
    let err = serde_json::from_str::<Door>(r#"{"type":"door","opensor_not":1}"#);
    assert!(err.is_err());
}

#[test]
fn a_door_needs_a_solid_box_standing_upright() {
    let mut w = World::new("w", 1);
    // No shape.
    let err = w
        .add_entity(EntityDraft {
            components: vec![Component::Door(Door::new())],
            ..EntityDraft::default()
        })
        .unwrap_err()
        .to_string();
    assert!(err.contains("components.door"), "{err}");
    assert!(err.contains("no `shape`"), "{err}");
    // A tilted panel.
    let err = w
        .add_entity(EntityDraft {
            pitch_deg: 10.0,
            ..door_entity(Door::new())
        })
        .unwrap_err()
        .to_string();
    assert!(err.contains("components.door"), "{err}");
    assert!(err.contains("tilted"), "{err}");
    // A sphere.
    let err = w
        .add_entity(EntityDraft {
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Sphere,
                    ..Shape::default()
                }),
                Component::Door(Door::new()),
            ],
            ..EntityDraft::default()
        })
        .unwrap_err()
        .to_string();
    assert!(err.contains("components.door"), "{err}");
    assert!(err.contains("not a box"), "{err}");
    // A box that is not solid.
    let err = w
        .add_entity(EntityDraft {
            components: vec![
                Component::Shape(Shape {
                    solid: false,
                    ..Shape::default()
                }),
                Component::Door(Door::new()),
            ],
            ..EntityDraft::default()
        })
        .unwrap_err()
        .to_string();
    assert!(err.contains("components.door"), "{err}");
    assert!(err.contains("not solid"), "{err}");
    // A box without width.
    let err = w
        .add_entity(EntityDraft {
            components: vec![
                Component::Shape(Shape {
                    size: [0.0, 2.0, 0.04],
                    ..Shape::default()
                }),
                Component::Door(Door::new()),
            ],
            ..EntityDraft::default()
        })
        .unwrap_err()
        .to_string();
    assert!(err.contains("components.door"), "{err}");
    // A hidden box is still a panel.
    w.add_entity(EntityDraft {
        components: vec![
            Component::Shape(Shape {
                visible: false,
                size: [0.9, 2.0, 0.04],
                ..Shape::default()
            }),
            Component::Door(Door::new()),
        ],
        ..EntityDraft::default()
    })
    .unwrap();
    // And the same through the JSON of a document.
    let json = r#"{"gamecraft":1,"name":"w","seed":1,"next_entity_id":2,"entities":[
      {"id":1,"name":"Door","position":[0,0,0],"components":[
        {"type":"shape","kind":"box","size":[0.9,2,0.04]},{"type":"door","open_s":0.5}]}]}"#;
    let read = World::from_json(json).unwrap();
    assert_eq!(
        read.entity(EntityId(1)).unwrap().door().unwrap().open_s,
        0.5
    );
    let bad = json.replace(r#""kind":"box""#, r#""kind":"sphere""#);
    let err = World::from_json(&bad).unwrap_err().to_string();
    assert!(err.contains("components.door"), "{err}");
}

#[test]
fn a_door_is_not_a_body_a_joint_or_a_character() {
    let mut w = World::new("w", 1);
    for (extra, word) in [
        (Component::Body(Body::default()), "`body`"),
        (Component::Character(Character::default()), "character"),
    ] {
        let err = w
            .add_entity(EntityDraft {
                components: vec![panel(), Component::Door(Door::new()), extra],
                ..EntityDraft::default()
            })
            .unwrap_err()
            .to_string();
        assert!(err.contains("components.door"), "{err}");
        assert!(err.contains(word), "{err}");
    }
    // A joint on a body that is a door is refused too; a joint without a body is the joint's
    // own error.
    let err = w
        .add_entity(EntityDraft {
            components: vec![
                panel(),
                Component::Door(Door::new()),
                Component::Body(Body::default()),
                Component::Joint(joint()),
            ],
            ..EntityDraft::default()
        })
        .unwrap_err()
        .to_string();
    assert!(err.contains("components.door"), "{err}");
    assert!(err.contains("`joint`"), "{err}");
    // A body that arrives after the door is refused by the world's check.
    let (mut w, id) = world_with(Door::new());
    w.entity_mut(id)
        .unwrap()
        .set_component(Component::Body(Body::default()));
    let err = check(&w).unwrap_err().to_string();
    assert!(err.contains("components.door"), "{err}");
}

#[test]
fn the_numbers_of_a_door_have_ranges_that_name_the_field() {
    for (door, field) in [
        (
            Door {
                open_s: 0.0,
                ..Door::new()
            },
            "door.open_s",
        ),
        (
            Door {
                open_s: DOOR_OPEN_S_MAX + 1.0,
                ..Door::new()
            },
            "door.open_s",
        ),
        (
            Door {
                open_s: f64::NAN,
                ..Door::new()
            },
            "door.open_s",
        ),
        (
            Door {
                swing_deg: 0.0,
                ..Door::new()
            },
            "door.swing_deg",
        ),
        (
            Door {
                swing_deg: DOOR_SWING_MAX_DEG + 0.5,
                ..Door::new()
            },
            "door.swing_deg",
        ),
        (
            Door {
                close_after_s: Some(0.0),
                ..Door::new()
            },
            "door.close_after_s",
        ),
        (
            Door {
                close_after_s: Some(DOOR_CLOSE_AFTER_S_MAX + 1.0),
                ..Door::new()
            },
            "door.close_after_s",
        ),
        (
            Door {
                close_after_s: Some(f64::NAN),
                ..Door::new()
            },
            "door.close_after_s",
        ),
    ] {
        let err = door
            .validate(crate::error::Ctx::WORLD)
            .unwrap_err()
            .to_string();
        assert!(err.contains(field), "{field}: {err}");
    }
    // The edges of the ranges pass.
    for door in [
        Door {
            open_s: 0.05,
            ..Door::new()
        },
        Door {
            open_s: DOOR_OPEN_S_MAX,
            ..Door::new()
        },
        Door {
            swing_deg: -DOOR_SWING_MAX_DEG,
            ..Door::new()
        },
        Door {
            close_after_s: Some(DOOR_CLOSE_AFTER_S_MIN),
            ..Door::new()
        },
        Door {
            close_after_s: Some(DOOR_CLOSE_AFTER_S_MAX),
            ..Door::new()
        },
    ] {
        door.validate(crate::error::Ctx::WORLD).unwrap();
    }
}

/// `close_after_s` is written only when it is set, in `door.set` `null` takes it off, and the
/// seconds count up to whole ticks, rounded up, for the simulation's countdown.
#[test]
fn close_after_s_is_written_only_when_set_and_counts_up_to_whole_ticks() {
    let (w, id) = world_with(Door::new());
    let text = w.to_json().unwrap();
    assert!(!text.contains("close_after_s"), "{text}");
    // Not a whole number of ticks: rounded up, so a door never closes sooner than it says.
    for (seconds, ticks) in [(2.0, 120), (0.05, 3), (0.1, 6), (0.101, 7), (1.0 / 60.0, 1)] {
        let door = Door {
            close_after_s: Some(seconds),
            ..Door::new()
        };
        assert_eq!(door.close_after_ticks(60), Some(ticks), "{seconds}");
    }
    assert_eq!(Door::new().close_after_ticks(60), None);
    let mut w = w;
    w.entity_mut(id).unwrap().door_mut().unwrap().close_after_s = Some(4.0);
    let text = w.to_json().unwrap();
    assert!(text.contains("\"close_after_s\": 4.0"), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    assert_eq!(
        back.entity(id).unwrap().door().unwrap().close_after_s,
        Some(4.0)
    );
    let read: Component =
        serde_json::from_value(json!({"type": "door", "close_after_s": 0.5})).unwrap();
    assert_eq!(
        read,
        Component::Door(Door {
            close_after_s: Some(0.5),
            ..Door::new()
        })
    );
    // As `door.set` writes it: `null` is the door that does not close by itself.
    let read: Component =
        serde_json::from_value(json!({"type": "door", "close_after_s": null})).unwrap();
    assert_eq!(read, Component::Door(Door::new()));
}

#[test]
fn the_panel_stands_where_the_hinge_and_the_angle_put_it() {
    let (w, id) = world_with(Door::new());
    let entity = w.entity(id).unwrap();
    let door = entity.door().unwrap();
    // Closed: the document's pose.
    assert_eq!(
        door.pose(entity, 0.0),
        Some(crate::DoorPose {
            position: [0.0; 3],
            rotation_y_deg: 0.0,
        })
    );
    // Left hinge, a quarter turn into its front: the centre has gone round the hinge at
    // (-0.45, 0, 0), half the panel's width away.
    let open = door.pose(entity, 90.0).unwrap();
    assert!(near(open.position, [-0.45, 0.0, -0.45]), "{open:?}");
    assert_eq!(open.rotation_y_deg, 90.0);
    // Half way: on the circle about the hinge, turned 45 degrees.
    let half = door.pose(entity, 45.0).unwrap();
    let expected = -0.45 + 0.45 * 2f64.sqrt() / 2.0;
    assert!(
        near(half.position, [expected, 0.0, -0.45 * 2f64.sqrt() / 2.0]),
        "{half:?}"
    );
    // The same door turned 90 degrees itself (facing west): its front is -x, so the panel
    // swings towards -x.
    let turned = EntityDraft {
        rotation_y_deg: 90.0,
        position: [10.0, 1.0, -3.0],
        ..door_entity(Door::new())
    };
    let turned = turned.into_entity(EntityId(5));
    let open = door.pose(&turned, 90.0).unwrap();
    assert!(
        near(open.position, [10.0 - 0.45, 1.0, -3.0 + 0.45]),
        "{open:?}"
    );
    assert_eq!(open.rotation_y_deg, 180.0);
    // The right hinge swings the other way, into its back.
    let right = Door {
        hinge: Hinge::Right,
        ..Door::new()
    };
    let open = right.pose(entity, 90.0).unwrap();
    assert!(near(open.position, [0.45, 0.0, 0.45]), "{open:?}");
    assert_eq!(open.rotation_y_deg, 90.0);
    // A negative swing goes the other way, and the angle wraps.
    let back = Door {
        swing_deg: -90.0,
        ..Door::new()
    };
    let open = back.pose(entity, -90.0).unwrap();
    assert!(near(open.position, [-0.45, 0.0, 0.45]), "{open:?}");
    assert_eq!(open.rotation_y_deg, 270.0);
    // Scale makes the panel bigger, and its pose with it.
    let big = EntityDraft {
        scale: crate::Scale::uniform(2.0),
        ..door_entity(Door::new())
    };
    let big = big.into_entity(EntityId(5));
    let open = door.pose(&big, 90.0).unwrap();
    assert!(near(open.position, [-0.9, 0.0, -0.9]), "{open:?}");
    // Not a number is no pose.
    assert!(door.pose(entity, f64::NAN).is_none());
    // The two sides of the doorway: the front and the back of the panel's centre.
    let sides = door.sides(entity, 1.0).unwrap();
    assert!(near(sides[0], [0.0, 0.0, -1.0]), "{sides:?}");
    assert!(near(sides[1], [0.0, 0.0, 1.0]), "{sides:?}");
    let sides = door.sides(&turned, 1.0).unwrap();
    assert!(near(sides[0], [10.0 - 1.0, 1.0, -3.0]), "{sides:?}");
    assert!(near(sides[1], [10.0 + 1.0, 1.0, -3.0]), "{sides:?}");
}

#[test]
fn a_door_stands_where_open_says_by_the_angle_of_its_swing() {
    let (w, id) = world_with(Door::new());
    let entity = w.entity(id).unwrap();
    let door = entity.door().unwrap();
    // Closed: where the document puts the entity, whatever the swing.
    assert_eq!(Door::standing_angle(false, 90.0), 0.0);
    assert_eq!(Door::standing_angle(false, -120.0), 0.0);
    assert_eq!(door.standing_pose(false, entity), door.pose(entity, 0.0));
    assert_eq!(
        door.standing_pose(false, entity),
        Some(crate::DoorPose {
            position: [0.0; 3],
            rotation_y_deg: 0.0,
        })
    );
    // Open: at the end of its swing, its sign kept, wherever the hinge and the turn of the
    // entity put the panel.
    assert_eq!(Door::standing_angle(true, 90.0), 90.0);
    assert_eq!(Door::standing_angle(true, -120.0), -120.0);
    assert_eq!(Door::standing_angle(true, 45.0), 45.0);
    let open = door.standing_pose(true, entity).unwrap();
    assert_eq!(open, door.pose(entity, door.open_angle()).unwrap());
    assert!(near(open.position, [-0.45, 0.0, -0.45]), "{open:?}");
    assert_eq!(open.rotation_y_deg, 90.0);
    // A door whose component says it stands open, on its own flag: at the end of its swing,
    // with its hinge.
    let (w, id) = world_with(Door {
        open: true,
        swing_deg: 45.0,
        hinge: Hinge::Right,
        ..Door::default()
    });
    let entity = w.entity(id).unwrap();
    let set = entity.door().unwrap();
    let standing = set.standing_pose(set.open, entity).unwrap();
    assert_eq!(standing, set.pose(entity, 45.0).unwrap());
    assert!(
        near(
            standing.position,
            [
                0.45 - 0.45 * 2f64.sqrt() / 2.0,
                0.0,
                0.45 * 2f64.sqrt() / 2.0
            ]
        ),
        "{standing:?}"
    );
    assert_eq!(standing.rotation_y_deg, 45.0);
    // The entity itself is where the document put it: the closed pose.
    assert_eq!(entity.position, [0.0; 3]);
    assert_eq!(entity.rotation_y_deg, 0.0);
    // No panel to swing, no pose.
    let bare = EntityDraft {
        components: vec![Component::Door(Door {
            open: true,
            ..Door::default()
        })],
        ..EntityDraft::default()
    }
    .into_entity(EntityId(9));
    assert!(bare.door().unwrap().standing_pose(true, &bare).is_none());
}

/// A character's disc at `(x, z)` on the floor, 0.3 m round and 1.8 m tall.
fn at(x: f64, z: f64) -> Disc {
    Disc {
        centre: [x, 0.0, z],
        radius_m: 0.3,
        height_m: 1.8,
    }
}

#[test]
fn the_sweep_of_a_closing_panel_meets_who_stands_in_its_way() {
    let (w, id) = world_with(Door::new());
    let entity = w.entity(id).unwrap();
    let door = entity.door().unwrap();
    // Fully open, closing: the panel sweeps the quarter circle in front of it, from the
    // hinge at (-0.45, 0).
    let closing = |disc| sweep_meets(door, entity, 90.0, 0.0, disc);
    assert!(closing(at(-0.2, -0.4)), "in the doorway, in front");
    assert!(closing(at(-0.7, -0.2)), "beside the hinge, in the swing");
    assert!(closing(at(0.0, 0.0)), "in the closed panel's place");
    assert!(
        !closing(at(0.0, 0.6)),
        "behind the closed panel, clear of it"
    );
    assert!(!closing(at(-0.6, 0.6)), "behind, beside the swing");
    assert!(!closing(at(-1.4, -0.4)), "beyond the panel's reach");
    assert!(
        !closing(at(1.2, -0.4)),
        "the other side of the doorway, off the swing"
    );
    // The last few degrees: only what stands in the doorway.
    let nearly = |disc| sweep_meets(door, entity, 10.0, 0.0, disc);
    assert!(nearly(at(0.0, 0.0)));
    assert!(nearly(at(0.2, -0.2)));
    assert!(
        !nearly(at(-0.2, -0.8)),
        "where the panel was, not where it goes"
    );
    // A panel that does not move meets what touches it.
    assert!(sweep_meets(door, entity, 90.0, 90.0, at(-0.5, -0.45)));
    assert!(!sweep_meets(door, entity, 90.0, 90.0, at(0.5, -0.45)));
    // Somebody under the floor or above the panel is not met.
    assert!(!sweep_meets(
        door,
        entity,
        90.0,
        0.0,
        Disc {
            centre: [-0.2, -2.0, -0.4],
            ..at(0.0, 0.0)
        }
    ));
    assert!(!sweep_meets(
        door,
        entity,
        90.0,
        0.0,
        Disc {
            centre: [-0.2, 2.5, -0.4],
            ..at(0.0, 0.0)
        }
    ));
    // On a step below: the panel's base is at the entity's y, and a character's head above
    // it is met.
    assert!(sweep_meets(
        door,
        entity,
        90.0,
        0.0,
        Disc {
            centre: [-0.2, -0.2, -0.4],
            ..at(0.0, 0.0)
        }
    ));
    // Turning as the entity is turned, the sweep turns with it: facing west, the front
    // is -x.
    let turned = EntityDraft {
        rotation_y_deg: 90.0,
        ..door_entity(Door::new())
    }
    .into_entity(EntityId(5));
    let west = |x: f64, z: f64| sweep_meets(door, &turned, 90.0, 0.0, at(x, z));
    assert!(west(-0.4, 0.2));
    assert!(west(-0.4, -0.2));
    assert!(!west(0.4, 0.2));
    assert!(!west(0.4, -0.2));
    // The right hinge sweeps the quarter circle behind the panel.
    let right = Door {
        hinge: Hinge::Right,
        ..Door::new()
    };
    assert!(sweep_meets(&right, entity, 90.0, 0.0, at(0.2, 0.4)));
    assert!(!sweep_meets(&right, entity, 90.0, 0.0, at(-0.2, -0.4)));
    // Not a number, or no panel: nobody.
    assert!(!sweep_meets(door, entity, f64::NAN, 0.0, at(0.0, 0.0)));
    let bare = EntityDraft::default().into_entity(EntityId(5));
    assert!(!sweep_meets(door, &bare, 90.0, 0.0, at(0.0, 0.0)));
}

#[test]
fn the_key_is_an_item_of_the_world_and_goes_when_the_item_goes() {
    let mut w = World::new("w", 1);
    let door = w
        .add_entity(door_entity(Door {
            locked: true,
            key: Some(EntityId(2)),
            ..Door::new()
        }))
        .unwrap();
    // Nothing is 2 yet.
    let err = check(&w).unwrap_err().to_string();
    assert!(err.contains("door.key"), "{err}");
    // A shape is not an item.
    let _crate = w
        .add_entity(EntityDraft {
            name: "Crate".into(),
            components: vec![Component::Shape(Shape::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let err = check(&w).unwrap_err().to_string();
    assert!(err.contains("door.key"), "{err}");
    assert!(err.contains("`item`"), "{err}");
    let _ = w.remove_entity(EntityId(2)).unwrap();
    let key = w
        .add_entity(EntityDraft {
            name: "Key".into(),
            components: vec![Component::Item(Item::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    assert_eq!(key, EntityId(3));
    w.entity_mut(door).unwrap().door_mut().unwrap().key = Some(key);
    check(&w).unwrap();
    assert_eq!(w.keyed_to(&[key]), vec![door]);
    // A key that leaves takes its name off the door: the door stays locked, with no key.
    let removed = w.remove_entity(key).unwrap();
    assert!(removed.item().is_some());
    let door_entity = w.entity(door).unwrap();
    assert!(door_entity.door().unwrap().locked);
    assert_eq!(door_entity.door().unwrap().key, None);
    check(&w).unwrap();
    assert!(w.keyed_to(&[key]).is_empty());
    // The same when many go at once.
    let key = w
        .add_entity(EntityDraft {
            name: "Key".into(),
            components: vec![Component::Item(Item::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    w.entity_mut(door).unwrap().door_mut().unwrap().key = Some(key);
    check(&w).unwrap();
    assert_eq!(w.remove_entities(&[key]), 1);
    assert_eq!(w.entity(door).unwrap().door().unwrap().key, None);
    // The document names the key while there is one.
    let key = w
        .add_entity(EntityDraft {
            name: "Key".into(),
            components: vec![Component::Item(Item::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    w.entity_mut(door).unwrap().door_mut().unwrap().key = Some(key);
    check(&w).unwrap();
    let text = w.to_json().unwrap();
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    let door_json = json["entities"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|e| e["id"] == door.0)
        .and_then(|e| e["components"].as_array())
        .and_then(|c| c.iter().find(|c| c["type"] == "door"))
        .cloned()
        .unwrap_or_default();
    assert_eq!(door_json["type"], json!("door"));
    assert_eq!(door_json["locked"], json!(true));
    assert_eq!(door_json["key"], json!(key.0));
    assert_eq!(door_json.as_object().map(|o| o.len()), Some(3));
}

#[test]
fn a_door_is_no_kind_for_a_nav_link_or_for_can() {
    let mut w = World::new("w", 1);
    let err = w
        .add_entity(EntityDraft {
            name: "Link".into(),
            components: vec![Component::NavLink(crate::NavLink::between(
                crate::nav_link::LinkKind::Door,
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 2.0],
            ))],
            ..EntityDraft::default()
        })
        .unwrap_err()
        .to_string();
    assert!(err.contains("nav_link.kind"), "{err}");
    let err = w
        .add_entity(EntityDraft {
            name: "Walker".into(),
            components: vec![Component::Character(Character {
                can: Some(vec![crate::nav_link::LinkKind::Door]),
                ..Character::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap_err()
        .to_string();
    assert!(err.contains("character.can[0]"), "{err}");
    // And from JSON, where the kind is a name.
    let err = serde_json::from_value::<crate::nav_link::LinkKind>(json!("door")).unwrap();
    assert_eq!(err, crate::nav_link::LinkKind::Door);
    assert_eq!(err.name(), "door");
    assert_eq!(err.index(), 3);
}

#[test]
fn the_door_events_are_whens() {
    for when in [
        When::DoorOpened {
            target: None,
            who: None,
        },
        When::DoorClosed {
            target: None,
            who: None,
        },
        When::DoorLockedRefused {
            target: None,
            who: None,
        },
        When::DoorUnlocked {
            target: None,
            who: None,
        },
    ] {
        assert!(when.has_who());
        assert!(when.has_target());
    }
    assert_eq!(
        When::DoorOpened {
            target: None,
            who: None
        }
        .event(),
        "door_opened"
    );
    assert_eq!(
        When::DoorClosed {
            target: None,
            who: None
        }
        .event(),
        "door_closed"
    );
    assert_eq!(
        When::DoorLockedRefused {
            target: None,
            who: None
        }
        .event(),
        "door_locked_refused"
    );
    assert_eq!(
        When::DoorUnlocked {
            target: None,
            who: None
        }
        .event(),
        "door_unlocked"
    );
    let read: When =
        serde_json::from_value(json!({"event": "door_locked_refused", "target": 4})).unwrap();
    assert_eq!(
        read,
        When::DoorLockedRefused {
            target: Some(crate::scenario::EntityRef("4".to_owned())),
            who: None,
        }
    );
}
