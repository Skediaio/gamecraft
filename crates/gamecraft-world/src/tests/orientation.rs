//! Pitch and roll on entities: the file, validation, the colliders of models, and a tilted
//! instance carrying its children.

use super::{EXAMPLE_PRETTY, example_world, full_world};
use crate::{
    Component, EntityDraft, EntityId, Model, ModelBounds, ModelBox, ModelCollider, Prefab,
    PrefabChild, Scale, Shape, ShapeKind, Spawn, World,
};
use gamecraft_math::Orientation;
use std::collections::BTreeMap;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn close3(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| close(*x, y))
}

fn tilted(pitch_deg: f64, roll_deg: f64) -> EntityDraft {
    EntityDraft {
        name: "Plank".into(),
        position: [1.0, 2.0, 3.0],
        rotation_y_deg: 30.0,
        pitch_deg,
        roll_deg,
        components: vec![Component::Shape(Shape {
            visible: true,
            kind: ShapeKind::Box,
            size: [1.0, 4.0, 0.5],
            color: [0.5; 3],
            solid: true,
            ..crate::Shape::default()
        })],
        ..EntityDraft::default()
    }
}

#[test]
fn a_file_without_pitch_and_roll_reads_and_writes_as_it_did() {
    let w = World::from_json(EXAMPLE_PRETTY).unwrap();
    assert_eq!(w, example_world());
    for e in w.entities() {
        assert_eq!((e.pitch_deg, e.roll_deg), (0.0, 0.0), "{:?}", e.id);
        assert!(e.orientation().is_upright());
    }
    assert_eq!(w.to_json().unwrap(), EXAMPLE_PRETTY);
    let text = full_world().to_json().unwrap();
    assert!(!text.contains("pitch_deg") && !text.contains("roll_deg"));
    let back = World::from_json(&text).unwrap();
    assert_eq!(&back, &full_world());
    // Zeroes in a file are read, and not written again.
    let with_zeroes = text.replace(
        "\"rotation_y_deg\": 0.0",
        "\"rotation_y_deg\": 0.0,\n      \"pitch_deg\": 0.0,\n      \"roll_deg\": -0.0",
    );
    assert!(with_zeroes.contains("pitch_deg"));
    let w = World::from_json(&with_zeroes).unwrap();
    assert_eq!(w.to_json().unwrap(), text);
}

#[test]
fn pitch_and_roll_are_written_after_the_yaw_only_when_set_and_read_back_to_the_bit() {
    let mut w = World::new("Tilt", 1);
    w.add_entity(tilted(12.5, -0.25)).unwrap();
    w.add_entity(tilted(0.0, 0.0)).unwrap();
    w.add_entity(tilted(0.1 + 0.2, 1.0 / 3.0)).unwrap();
    let text = w.to_json().unwrap();
    // Pretty, one field a line, right after the yaw.
    let at = text
        .find("\"rotation_y_deg\": 30.0")
        .expect("the first entity");
    let one = &text[at..at + 110];
    assert!(
        one.starts_with(
            "\"rotation_y_deg\": 30.0,\n      \"pitch_deg\": 12.5,\n      \"roll_deg\": -0.25,\n"
        ),
        "{one}"
    );
    let two_at = text.find("\"id\": 2").expect("the second entity");
    let three_at = text.find("\"id\": 3").expect("the third entity");
    let two = &text[two_at..three_at];
    assert!(
        !two.contains("pitch_deg") && !two.contains("roll_deg"),
        "{two}"
    );
    let three = &text[three_at..];
    assert!(
        three.contains("\"pitch_deg\": 0.30000000000000004")
            && three.contains("\"roll_deg\": 0.3333333333333333"),
        "{three}"
    );
    let back = World::from_json(&text).unwrap();
    assert_eq!(&back, &w);
    assert_eq!(back.to_json().unwrap(), text);
    let e = back.entity(EntityId(3)).unwrap();
    assert_eq!(e.pitch_deg.to_bits(), (0.1f64 + 0.2).to_bits());
    assert_eq!(e.roll_deg.to_bits(), (1.0f64 / 3.0).to_bits());
    assert_eq!(e.rotation_y_deg, 30.0);
    assert_eq!(
        e.orientation(),
        Orientation {
            yaw_deg: 30.0,
            pitch_deg: 0.1 + 0.2,
            roll_deg: 1.0 / 3.0
        }
    );
}

#[test]
fn pitch_and_roll_out_of_range_or_not_finite_are_refused_naming_the_field() {
    for (field, value) in [
        ("pitch_deg", 180.5),
        ("pitch_deg", -181.0),
        ("pitch_deg", f64::NAN),
        ("roll_deg", 1e300),
        ("roll_deg", f64::NEG_INFINITY),
    ] {
        let mut w = World::new("Bad", 1);
        let e = w
            .add_entity(if field == "pitch_deg" {
                tilted(value, 0.0)
            } else {
                tilted(0.0, value)
            })
            .unwrap_err();
        let msg = e.to_string();
        assert!(msg.contains(field), "{msg}");
        assert!(msg.contains("-180 to 180 degrees"), "{msg}");
        assert!(msg.contains("entity 1"), "{msg}");
        assert_eq!(w.entity_count(), 0);
    }
    // The limits themselves are fine.
    let mut w = World::new("Edges", 1);
    w.add_entity(tilted(180.0, -180.0)).unwrap();
    w.validate().unwrap();
    // And in a file.
    let text = w
        .to_json()
        .unwrap()
        .replace("\"pitch_deg\": 180.0", "\"pitch_deg\": 180.5");
    let e = World::from_json(&text).unwrap_err().to_string();
    assert!(
        e.contains("pitch_deg") && e.contains("180.5") && e.contains("-180 to 180"),
        "{e}"
    );
}

fn rack_prefab() -> Prefab {
    Prefab {
        id: "rack".into(),
        name: "Rack".into(),
        components: Vec::new(),
        children: vec![PrefabChild {
            name: "shelf".into(),
            offset: [1.0, 0.5, 0.0],
            rotation_y_deg: 90.0,
            prefab: None,
            components: vec![Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [0.2, 0.2, 2.0],
                color: [0.5; 3],
                solid: true,
                ..crate::Shape::default()
            })],
        }],
    }
}

fn front(o: Orientation) -> [f64; 3] {
    o.turn([0.0, 0.0, -1.0])
}

#[test]
fn a_tilted_instance_is_spawned_and_moved_with_its_children_which_stay_derived() {
    let mut w = World::new("Rack", 1);
    w.put_prefab(rack_prefab()).unwrap();
    let spawned = w
        .spawn_prefab(
            "rack",
            Spawn {
                position: [10.0, 0.0, 0.0],
                rotation_y_deg: 30.0,
                pitch_deg: 20.0,
                roll_deg: -10.0,
                ..Spawn::default()
            },
        )
        .unwrap();
    let parent = w.entity(spawned.id).unwrap();
    assert!(!parent.orientation().is_upright() && parent.pitch_deg == 20.0);
    let child = w.entity(EntityId(2)).unwrap();
    let o = parent.orientation();
    let at = o.turn([1.0, 0.5, 0.0]);
    assert!(
        close3(child.position, [10.0 + at[0], at[1], at[2]]),
        "{:?}",
        child.position
    );
    let wanted = o.then(Orientation::yaw(90.0));
    assert!(close3(front(child.orientation()), front(wanted)));
    assert!(!child.orientation().is_upright());
    // Derived data: the file keeps only the instance.
    let text = w.to_json().unwrap();
    assert!(
        text.contains("\"pitch_deg\": 20.0") && text.contains("\"roll_deg\": -10.0"),
        "{text}"
    );
    assert!(!text.contains("child_edits"), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(&back, &w, "placed again on reading, to the bit");
    // Moving the instance (as entity.set does) carries the child rigidly.
    let place = Orientation {
        yaw_deg: 200.0,
        pitch_deg: 45.0,
        roll_deg: 30.0,
    };
    w.place_entity_oriented(spawned.id, [-5.0, 1.0, 7.0], place)
        .unwrap();
    let parent = w.entity(spawned.id).unwrap();
    let child = w.entity(EntityId(2)).unwrap();
    assert_eq!(parent.position, [-5.0, 1.0, 7.0]);
    assert_eq!(parent.orientation(), place);
    let at = place.turn([1.0, 0.5, 0.0]);
    assert!(close3(
        child.position,
        [-5.0 + at[0], 1.0 + at[1], 7.0 + at[2]]
    ));
    assert!(close3(
        front(child.orientation()),
        front(place.then(Orientation::yaw(90.0)))
    ));
    let text = w.to_json().unwrap();
    assert!(!text.contains("child_edits"), "still derived: {text}");
    assert_eq!(&World::from_json(&text).unwrap(), &w);
    // Standing it up again is the same move, with nothing tilted.
    w.place_entity_oriented(spawned.id, [0.0; 3], Orientation::yaw(90.0))
        .unwrap();
    let child = w.entity(EntityId(2)).unwrap();
    assert_eq!(child.orientation(), Orientation::yaw(180.0));
    // The shelf (a metre to the rack's right, half a metre up) now stands half a metre
    // north of it.
    assert!(
        close3(child.position, [0.0, 0.5, -1.0]),
        "{:?}",
        child.position
    );
}

#[test]
fn an_edited_child_keeps_its_own_tilt_relative_to_a_moved_parent() {
    let mut w = World::new("Rack", 1);
    w.put_prefab(rack_prefab()).unwrap();
    let spawned = w.spawn_prefab("rack", Spawn::default()).unwrap();
    // The shelf tipped on its own, then the rack moved and turned.
    let child = w.entity_mut(EntityId(2)).unwrap();
    child.pitch_deg = 15.0;
    child.validate().unwrap();
    w.place_entity_oriented(spawned.id, [4.0, 0.0, 4.0], Orientation::yaw(90.0))
        .unwrap();
    let child = w.entity(EntityId(2)).unwrap();
    assert!(
        close(child.pitch_deg, 15.0) && close(child.rotation_y_deg, 180.0),
        "its own tilt is kept: {:?}",
        child.orientation()
    );
    let text = w.to_json().unwrap();
    assert!(
        text.contains("child_edits") && text.contains("\"pitch_deg\""),
        "{text}"
    );
    assert_eq!(&World::from_json(&text).unwrap(), &w);
}

#[test]
fn the_collider_boxes_of_a_model_follow_the_tilt() {
    let mut w = World::new("Model", 1);
    w.set_model_bounds(BTreeMap::from([(
        "m/house.glb".to_string(),
        ModelBounds {
            min: [-2.0, 0.0, -1.0],
            max: [2.0, 4.0, 1.0],
        },
    )]));
    let id = w
        .add_entity(EntityDraft {
            position: [10.0, 5.0, -3.0],
            pitch_deg: 90.0,
            components: vec![Component::Model(Model {
                solid: true,
                collider: ModelCollider::Box,
                ..Model::of("m/house.glb")
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let e = w.entity(id).unwrap();
    let b = w.model_box(e).unwrap();
    assert_eq!(b.half, [2.0, 2.0, 1.0]);
    // The box's centre (2 m up in the model's frame) is now 2 m south of the base: on its
    // back, the model's top points south.
    assert!(close3(b.center, [10.0, 5.0, -1.0]), "{:?}", b.center);
    assert_eq!((b.yaw_deg, b.pitch_deg, b.roll_deg), (0.0, 90.0, 0.0));
    assert_eq!(b.orientation(), e.orientation());
    // Without a tilt it is the box it always was.
    let upright = w.entity_mut(id).unwrap();
    upright.pitch_deg = 0.0;
    let b = w.model_box(w.entity(id).unwrap()).unwrap();
    assert_eq!(
        b,
        ModelBox {
            center: [10.0, 7.0, -3.0],
            half: [2.0, 2.0, 1.0],
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
        }
    );
}

#[test]
fn a_scale_per_axis_and_a_tilt_go_together_and_stay_as_written() {
    let mut w = World::new("Both", 1);
    let mut draft = tilted(10.0, 20.0);
    draft.scale = Scale::per_axis(2.0, 1.0, 0.5);
    w.add_entity(draft).unwrap();
    let back = World::from_json(&w.to_json().unwrap()).unwrap();
    assert_eq!(&back, &w);
    let e = back.entity(EntityId(1)).unwrap();
    assert_eq!(e.scale.get(), [2.0, 1.0, 0.5]);
    assert_eq!((e.pitch_deg, e.roll_deg), (10.0, 20.0));
}

#[test]
fn a_character_stands_upright_and_cannot_be_tilted() {
    let mut w = World::new("Walk", 1);
    let id = w
        .add_entity(EntityDraft {
            name: "Walker".into(),
            components: vec![Component::Character(crate::Character::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let e = w.entity_mut(id).unwrap();
    e.roll_deg = 5.0;
    let msg = w.validate().unwrap_err().to_string();
    assert!(
        msg.contains("roll_deg") && msg.contains("stands upright"),
        "{msg}"
    );
    let e = w.entity_mut(id).unwrap();
    e.roll_deg = 0.0;
    e.pitch_deg = 5.0;
    let msg = w.validate().unwrap_err().to_string();
    assert!(
        msg.contains("pitch_deg") && msg.contains("stands upright"),
        "{msg}"
    );
    let e = w.entity_mut(id).unwrap();
    e.pitch_deg = 0.0;
    w.validate().unwrap();
    // And from a file.
    let text = w.to_json().unwrap().replace(
        "\"rotation_y_deg\": 0.0,\n      \"scale\": 1.0,",
        "\"rotation_y_deg\": 0.0,\n      \"pitch_deg\": 3.0,\n      \"scale\": 1.0,",
    );
    assert!(text.contains("\"pitch_deg\": 3.0"));
    let msg = World::from_json(&text).unwrap_err().to_string();
    assert!(
        msg.contains("pitch_deg") && msg.contains("stands upright"),
        "{msg}"
    );
}
