//! A child of any entity ([`World::add_entity_under`], [`World::attach`] and
//! [`World::detach`]): the frame its place is read in, the world pose it keeps, that it rides
//! with its parent, the cycles and the depths refused, what a child of a mover may be, and
//! what the document makes of it.

use crate::limits::MAX_HIERARCHY_DEPTH;
use crate::{
    Body, Character, Component, EntityDraft, EntityId, Prefab, PrefabChild, Scale, Shape, World,
};
use gamecraft_math::Orientation;

/// A solid box of 1 m.
fn solid() -> Component {
    Component::Shape(Shape::default())
}

/// A box nothing meets.
fn marker() -> Component {
    Component::Shape(Shape {
        solid: false,
        ..Shape::default()
    })
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= 1e-9)
}

/// An entity with a name and components, at the origin.
fn plain(name: &str, components: Vec<Component>) -> EntityDraft {
    EntityDraft {
        name: name.into(),
        components,
        ..EntityDraft::default()
    }
}

/// A truck turned a quarter to the left at (10, 0, 20).
fn truck(w: &mut World) -> EntityId {
    w.add_entity(EntityDraft {
        name: "Truck".into(),
        position: [10.0, 0.0, 20.0],
        rotation_y_deg: 90.0,
        components: vec![solid()],
        ..EntityDraft::default()
    })
    .unwrap()
}

#[test]
fn added_below_a_parent_it_is_placed_in_the_parents_frame() {
    // The place given is where the entity stands in the parent's frame, as a prefab child's
    // `offset`: -Z the parent's forward, +X its right, scaled by the parent's scale.
    let mut w = World::new("w", 1);
    let truck = w
        .add_entity(EntityDraft {
            name: "Truck".into(),
            position: [10.0, 0.0, 20.0],
            rotation_y_deg: 90.0,
            scale: Scale::uniform(2.0),
            components: vec![solid()],
            ..EntityDraft::default()
        })
        .unwrap();
    let before = w.next_entity_id();
    let mirror = w
        .add_entity_under(
            EntityDraft {
                position: [0.6, 1.2, 0.0],
                rotation_y_deg: 10.0,
                ..plain("Mirror", vec![marker()])
            },
            truck,
        )
        .unwrap();
    assert_eq!(mirror, before);
    let e = w.entity(mirror).unwrap();
    assert_eq!(e.parent, Some(truck));
    assert_eq!(e.prefab_child, None);
    assert_eq!(e.scale, Scale::ONE, "its scale is its own");
    // 1.2 m to the truck's right (0.6 times its scale of 2), which is -Z of the world: it
    // stands 2.4 m up, turned 100 degrees.
    assert!(near(e.position, [10.0, 2.4, 18.8]), "{:?}", e.position);
    assert!(
        (e.rotation_y_deg - 100.0).abs() <= 1e-9,
        "{}",
        e.rotation_y_deg
    );
    w.validate().unwrap();
    // Without the parent the same draft is a free entity where the place says.
    let free = w
        .add_entity(EntityDraft {
            position: [0.6, 1.2, 0.0],
            ..plain("Mirror", vec![marker()])
        })
        .unwrap();
    assert_eq!(w.entity(free).unwrap().position, [0.6, 1.2, 0.0]);
    // A parent that does not exist, or a body below another: refused, and no id is used up.
    let next = w.next_entity_id();
    let e = w
        .add_entity_under(EntityDraft::default(), EntityId(99))
        .unwrap_err()
        .to_string();
    assert!(e.contains("parent") && e.contains("99"), "{e}");
    let e = w
        .add_entity_under(
            plain("Ball", vec![solid(), Component::Body(Body::default())]),
            truck,
        )
        .unwrap_err()
        .to_string();
    assert!(e.contains("free entity"), "{e}");
    assert_eq!(w.next_entity_id(), next);
    assert_eq!(w.entity_count(), 3);
}

#[test]
fn attached_it_keeps_its_world_pose_and_rides_with_its_parent() {
    let mut w = World::new("w", 1);
    let truck = truck(&mut w);
    let crate_ = w
        .add_entity(EntityDraft {
            position: [10.0, 1.0, 18.8],
            rotation_y_deg: 100.0,
            ..plain("Crate", vec![marker()])
        })
        .unwrap();
    w.attach(crate_, truck, true).unwrap();
    let e = w.entity(crate_).unwrap();
    assert_eq!(e.parent, Some(truck));
    assert_eq!(e.prefab_child, None);
    assert_eq!(
        e.position,
        [10.0, 1.0, 18.8],
        "it does not move, to the bit"
    );
    assert_eq!(e.rotation_y_deg, 100.0);
    w.validate().unwrap();
    // The truck goes elsewhere, turned another way: the crate keeps its place in the truck's
    // frame (1.2 m to its right, 1 m up, turned 10 degrees to its left).
    w.place_entity_oriented(truck, [30.0, 0.0, 40.0], Orientation::yaw(0.0))
        .unwrap();
    let e = w.entity(crate_).unwrap();
    assert!(near(e.position, [31.2, 1.0, 40.0]), "{:?}", e.position);
    assert!(
        (e.rotation_y_deg - 10.0).abs() <= 1e-9,
        "{}",
        e.rotation_y_deg
    );
    w.validate().unwrap();
    // Attached again without keeping its world pose: it is put somewhere else first, and its
    // position and turn are read as its place in the truck's frame: it moves to where the
    // truck puts that place.
    w.place_entity_oriented(crate_, [1.2, 1.0, 0.0], Orientation::yaw(10.0))
        .unwrap();
    w.attach(crate_, truck, false).unwrap();
    let e = w.entity(crate_).unwrap();
    assert!(near(e.position, [31.2, 1.0, 40.0]), "{:?}", e.position);
    assert!(
        (e.rotation_y_deg - 10.0).abs() <= 1e-9,
        "{}",
        e.rotation_y_deg
    );
    w.validate().unwrap();
}

#[test]
fn detached_it_stays_where_it_is_and_stands_on_its_own() {
    let mut w = World::new("w", 1);
    let truck = truck(&mut w);
    let crate_ = w
        .add_entity(EntityDraft {
            position: [10.0, 1.0, 19.4],
            ..plain("Crate", vec![marker()])
        })
        .unwrap();
    w.attach(crate_, truck, true).unwrap();
    w.place_entity(truck, [30.0, 0.0, 40.0], 0.0).unwrap();
    let where_it_is = w.entity(crate_).unwrap().position;
    assert!(near(where_it_is, [30.6, 1.0, 40.0]), "{where_it_is:?}");
    w.detach(crate_).unwrap();
    let e = w.entity(crate_).unwrap();
    assert_eq!(e.parent, None);
    assert_eq!(e.prefab_child, None);
    assert_eq!(e.position, where_it_is, "it stays where it is, to the bit");
    // The truck moves and goes: the crate stays.
    w.place_entity(truck, [0.0, 0.0, 0.0], 0.0).unwrap();
    assert_eq!(w.entity(crate_).unwrap().position, where_it_is);
    w.remove_entity(truck);
    assert!(w.entity(crate_).is_some());
    w.validate().unwrap();
    // Twice is an error that says so, as is an entity that does not exist.
    let e = w.detach(crate_).unwrap_err().to_string();
    assert!(
        e.contains(&format!("entity {crate_}")) && e.contains("no parent"),
        "{e}"
    );
    let e = w.detach(EntityId(99)).unwrap_err().to_string();
    assert!(e.contains("99"), "{e}");
    let e = w
        .attach(EntityId(99), crate_, true)
        .unwrap_err()
        .to_string();
    assert!(e.contains("99"), "{e}");
    let e = w
        .attach(crate_, EntityId(99), true)
        .unwrap_err()
        .to_string();
    assert!(e.contains("parent") && e.contains("99"), "{e}");
}

#[test]
fn a_cycle_is_refused_naming_both_entities() {
    // An entity under itself, at any depth, would be its own ancestor.
    let mut w = World::new("w", 1);
    let a = w.add_entity(plain("A", vec![marker()])).unwrap();
    let b = w.add_entity(plain("B", vec![marker()])).unwrap();
    let c = w.add_entity(plain("C", vec![marker()])).unwrap();
    w.attach(b, a, true).unwrap();
    w.attach(c, b, true).unwrap();
    w.validate().unwrap();
    for (id, parent) in [(a, a), (a, b), (a, c)] {
        let e = w.attach(id, parent, true).unwrap_err().to_string();
        assert!(
            e.contains(&format!("entity {id}")) && e.contains(&format!("entity {parent}")),
            "{e}"
        );
        assert!(e.contains("below"), "{e}");
    }
    assert_eq!(w.entity(a).unwrap().parent, None);
    assert_eq!(w.entity(b).unwrap().parent, Some(a));
    assert_eq!(w.entity(c).unwrap().parent, Some(b));
    w.validate().unwrap();
    // Below a free entity the same attachment is fine.
    let d = w.add_entity(plain("D", vec![marker()])).unwrap();
    w.attach(a, d, true).unwrap();
    assert_eq!(w.entity(a).unwrap().parent, Some(d));
    w.validate().unwrap();
}

#[test]
fn a_chain_of_parents_is_at_most_sixteen_deep() {
    let mut w = World::new("w", 1);
    let first = w.add_entity(plain("One", vec![])).unwrap();
    let mut below = first;
    for _ in 0..MAX_HIERARCHY_DEPTH {
        below = w.add_entity_under(plain("Below", vec![]), below).unwrap();
    }
    // `below` has sixteen parents: the most. One more below it is refused by the cap, and
    // so is attaching a free entity under it.
    w.validate().unwrap();
    let e = w
        .add_entity_under(plain("Deeper", vec![]), below)
        .unwrap_err()
        .to_string();
    assert!(e.contains("deeper than") && e.contains("16"), "{e}");
    let other = w.add_entity(plain("Other", vec![])).unwrap();
    let e = w.attach(other, below, true).unwrap_err().to_string();
    assert!(e.contains("deeper than") && e.contains("16"), "{e}");
    assert_eq!(w.entity(other).unwrap().parent, None);
    // One level less: fine.
    let up = w.entity(below).unwrap().parent.unwrap();
    w.attach(other, up, true).unwrap();
    w.validate().unwrap();
}

#[test]
fn what_a_child_of_a_mover_may_be() {
    // A body is never a child: the physics moves it, not a parent.
    let mut w = World::new("w", 1);
    let truck = truck(&mut w);
    let ball = w
        .add_entity(plain(
            "Ball",
            vec![solid(), Component::Body(Body::default())],
        ))
        .unwrap();
    let e = w.attach(ball, truck, true).unwrap_err().to_string();
    assert!(
        e.contains(&format!("entity {ball}")) && e.contains("free entity"),
        "{e}"
    );
    assert_eq!(w.entity(ball).unwrap().parent, None);
    // The truck becomes a body: below it a child holds no collider and is no character.
    w.entity_mut(truck)
        .unwrap()
        .set_component(Component::Body(Body::default()));
    let solid_box = w.add_entity(plain("Box", vec![solid()])).unwrap();
    let e = w.attach(solid_box, truck, true).unwrap_err().to_string();
    assert!(
        e.contains(&format!("entity {solid_box}"))
            && e.contains(&format!("entity {truck}"))
            && e.contains("collider"),
        "{e}"
    );
    assert_eq!(w.entity(solid_box).unwrap().parent, None);
    let walker = w
        .add_entity(plain(
            "Walker",
            vec![Component::Character(Character::default())],
        ))
        .unwrap();
    let e = w.attach(walker, truck, true).unwrap_err().to_string();
    assert!(e.contains("no character"), "{e}");
    assert_eq!(w.entity(walker).unwrap().parent, None);
    let flag = w.add_entity(plain("Flag", vec![marker()])).unwrap();
    w.attach(flag, truck, true).unwrap();
    w.validate().unwrap();
    // Below the flag a solid box is below the truck too: refused naming the truck, two
    // levels up.
    let e = w
        .add_entity_under(plain("Plate", vec![solid()]), flag)
        .unwrap_err()
        .to_string();
    assert!(
        e.contains(&format!("entity {truck}")) && e.contains("2 levels up"),
        "{e}"
    );
    assert_eq!(w.entity_count(), 5);
    // Below a character a character walks there, and a solid box is refused as below a body.
    let e = w.attach(solid_box, walker, true).unwrap_err().to_string();
    assert!(
        e.contains(&format!("entity {walker}")) && e.contains("collider"),
        "{e}"
    );
    let rider = w
        .add_entity(plain(
            "Rider",
            vec![Component::Character(Character::default())],
        ))
        .unwrap();
    w.attach(rider, walker, true).unwrap();
    w.validate().unwrap();
    assert_eq!(w.entity(rider).unwrap().parent, Some(walker));
    // An entity comes to its parent with what is below it: a rack with a solid plate on it is
    // not attached below the body, and the error is the rack's, naming the plate.
    let rack = w.add_entity(plain("Rack", vec![marker()])).unwrap();
    let plate = w
        .add_entity_under(plain("Plate", vec![solid()]), rack)
        .unwrap();
    let e = w.attach(rack, truck, true).unwrap_err().to_string();
    assert!(
        e.contains(&format!("entity {rack}"))
            && e.contains(&format!("entity {truck}"))
            && e.contains(&format!("entity {plate}"))
            && e.contains("collider"),
        "{e}"
    );
    assert_eq!(w.entity(rack).unwrap().parent, None);
    assert_eq!(w.entity(plate).unwrap().parent, Some(rack));
    // A marker rack with a marker on it is.
    let mut light = w.entity(plate).unwrap().shape().cloned().unwrap();
    light.solid = false;
    w.entity_mut(plate)
        .unwrap()
        .set_component(Component::Shape(light));
    w.attach(rack, truck, true).unwrap();
    w.validate().unwrap();
    // The body the change gives an entity makes it answer for all of it: a rig with a
    // character below it (with a character below that one) is refused the body on the rig,
    // naming the character below.
    let mut w = World::new("w", 2);
    let rig = w.add_entity(plain("Rig", vec![marker()])).unwrap();
    let driver = w
        .add_entity_under(
            plain("Driver", vec![Component::Character(Character::default())]),
            rig,
        )
        .unwrap();
    w.add_entity_under(
        plain(
            "Passenger",
            vec![Component::Character(Character::default())],
        ),
        driver,
    )
    .unwrap();
    w.validate().unwrap();
    let valid = w.clone();
    w.entity_mut(rig)
        .unwrap()
        .set_component(Component::Body(Body::default()));
    let e = w.validate_change(&valid).unwrap_err().to_string();
    assert!(
        e.contains(&format!("entity {rig}"))
            && e.contains("no character")
            && e.contains(&format!("entity {driver}")),
        "{e}"
    );
    // The rig a character: both stand below it, and walk.
    let mut w = World::new("w", 3);
    let rig = w
        .add_entity(plain(
            "Rig",
            vec![Component::Character(Character::default())],
        ))
        .unwrap();
    let driver = w
        .add_entity_under(
            plain("Driver", vec![Component::Character(Character::default())]),
            rig,
        )
        .unwrap();
    w.add_entity_under(
        plain(
            "Passenger",
            vec![Component::Character(Character::default())],
        ),
        driver,
    )
    .unwrap();
    w.validate().unwrap();
}

#[test]
fn a_prefabs_child_attached_elsewhere_is_an_entity_of_its_own() {
    let mut w = World::new("w", 1);
    w.put_prefab(Prefab {
        id: "table".into(),
        name: "Table".into(),
        components: vec![solid()],
        children: vec![PrefabChild {
            name: "Leg".into(),
            offset: [0.0, -0.5, 0.0],
            rotation_y_deg: 0.0,
            prefab: None,
            components: vec![marker()],
        }],
    })
    .unwrap();
    let placed = w.spawn_prefab("table", crate::Spawn::default()).unwrap();
    let (table, leg) = (placed.id, placed.children[0]);
    assert_eq!(w.entity(leg).unwrap().prefab_child, Some(0));
    let pole = w.add_entity(plain("Pole", vec![marker()])).unwrap();
    let where_it_is = w.entity(leg).unwrap().position;
    w.attach(leg, pole, true).unwrap();
    let e = w.entity(leg).unwrap();
    assert_eq!(e.parent, Some(pole));
    assert_eq!(e.prefab_child, None);
    assert_eq!(e.position, where_it_is, "it does not move, to the bit");
    assert!(w.children(table).is_empty());
    w.validate().unwrap();
    // The document: the table without that leg, the leg under the pole; read back the same.
    let text = w.to_json().unwrap();
    let back = World::from_json(&text).unwrap();
    assert_eq!(back.entity(leg).unwrap().parent, Some(pole));
    assert!(back.children(table).is_empty());
    assert_eq!(back.to_json().unwrap(), text);
    // Detached from the pole it stands on its own, and reads back as it was written.
    w.detach(leg).unwrap();
    assert_eq!(w.entity(leg).unwrap().parent, None);
    let text = w.to_json().unwrap();
    let back = World::from_json(&text).unwrap();
    assert_eq!(back.entity(leg).unwrap().parent, None);
    assert_eq!(back.to_json().unwrap(), text);
}

/// A copy of another's world takes an entity under the id it has there: the next id is raised
/// to make room, never lowered (`World::reserve_entity_ids`, for a network client's document).
#[test]
fn a_reserved_id_can_be_restored_and_the_next_id_never_goes_down() {
    let mut w = World::new("copy", 1);
    let entity = {
        let mut other = World::new("other", 1);
        for _ in 0..4 {
            other.add_entity(plain("filler", vec![marker()])).unwrap();
        }
        let id = other.add_entity(plain("far", vec![marker()])).unwrap();
        other.entity(id).unwrap().clone()
    };
    assert!(w.restore_entity(entity.clone()).is_err());
    w.reserve_entity_ids(EntityId(entity.id.0 + 1));
    assert_eq!(w.restore_entity(entity.clone()).unwrap(), entity.id);
    assert_eq!(w.entity(entity.id), Some(&entity));
    w.reserve_entity_ids(EntityId(2));
    assert_eq!(w.next_entity_id(), EntityId(entity.id.0 + 1));
    // The next entity added takes the id after it.
    let next = w.add_entity(plain("new", vec![marker()])).unwrap();
    assert_eq!(next, EntityId(entity.id.0 + 1));
}

/// Id 0 is nobody (`EntityId::NOBODY`): an entity put back under it is refused by name, and
/// the first entity a world numbers is 1. A file that brings one in is refused in `document`.
#[test]
fn no_entity_is_put_back_as_nobody() {
    let mut w = World::new("copy", 1);
    let first = w.add_entity(plain("first", vec![marker()])).unwrap();
    assert_eq!(first, EntityId(1));
    let mut entity = w.entity(first).unwrap().clone();
    entity.id = EntityId::NOBODY;
    let e = w.restore_entity(entity).unwrap_err().to_string();
    assert!(e.contains("entity 0") && e.contains("start at 1"), "{e}");
    assert_eq!(w.entities().count(), 1);
}
