//! The body component: its fields and defaults, written only when set; the checks of the
//! component and of the entity that carries it; the file format; and an old world's text and
//! hash.

use crate::cooked::source_hash;
use crate::limits::{BODY_FRICTION_MAX, BODY_MASS_MAX_KG, BODY_MASS_MIN_KG};
use crate::{
    Body, Character, Component, DEFAULT_DENSITY_KG_M3, DEFAULT_FRICTION, DEFAULT_RESTITUTION,
    EntityDraft, EntityId, Model, Prefab, Scale, Shape, ShapeCollider, ShapeKind, World,
};

use super::EXAMPLE_PRETTY;

/// The source hash of the example document, pinned before the body component existed (FNV-1a
/// over `gamecraft-source`, the length and the bytes of the text). A world without bodies must
/// keep it.
const EXAMPLE_SOURCE_HASH: u64 = 0x7311_edd3_a91e_7cc5;

fn shape(kind: ShapeKind) -> Component {
    Component::Shape(Shape {
        kind,
        ..Shape::default()
    })
}

/// A crate of 1 m with a body, added to a new world; the error when the world refuses it.
fn crate_world(components: Vec<Component>) -> Result<World, crate::WorldError> {
    let mut w = World::new("w", 1);
    w.add_entity(EntityDraft {
        name: "Crate".into(),
        components,
        ..EntityDraft::default()
    })?;
    Ok(w)
}

fn refused(components: Vec<Component>) -> String {
    crate_world(components).unwrap_err().to_string()
}

#[test]
fn a_body_is_read_and_written_like_every_component() {
    assert_eq!(Component::Body(Body::default()).kind(), "body");
    assert!(Component::KINDS.contains(&"body"));
    // The sixteen of M0, then material, hit zones, plates, body, audio_zone, weapons, the
    // inventory's item, magazine and container, the navigation mesh's nav_link, the collision
    // layers, a treatment, the AI's team, the joints, the vehicles, the doors, the effect, the
    // tasks and workers, the 2D game's sprite and tilemap, the soil's load, the water that
    // runs's runoff_source, what an entity breaks into and the tool it digs with, and
    // the sound of an actuator.
    assert_eq!(Component::KINDS.len(), 43);
    // The component alone, with everything left out: a mass of 500 kg for a box of 1 m.
    let json = serde_json::to_string(&Component::Body(Body::default())).unwrap();
    assert_eq!(json, r#"{"type":"body"}"#);
    let full: Component =
        serde_json::from_str(r#"{"type":"body","mass_kg":20.0,"friction":0.7,"restitution":0.25}"#)
            .unwrap();
    assert_eq!(
        full,
        Component::Body(Body {
            events: false,
            events_above_impulse_ns: None,
            centre_of_mass_offset_m: [0.0; 3],
            carry: None,
            mass_kg: Some(20.0),
            friction: Some(0.7),
            restitution: Some(0.25),
        })
    );
    assert_eq!(
        serde_json::to_string(&full).unwrap(),
        r#"{"type":"body","mass_kg":20.0,"friction":0.7,"restitution":0.25}"#
    );
    // Written only when set, each on its own.
    let heavy: Component = serde_json::from_str(r#"{"type":"body","mass_kg":80}"#).unwrap();
    assert_eq!(
        serde_json::to_string(&heavy).unwrap(),
        r#"{"type":"body","mass_kg":80.0}"#
    );
    let bouncy: Component = serde_json::from_str(r#"{"type":"body","restitution":0.9}"#).unwrap();
    assert_eq!(
        serde_json::to_string(&bouncy).unwrap(),
        r#"{"type":"body","restitution":0.9}"#
    );
    assert_eq!(
        (DEFAULT_DENSITY_KG_M3, DEFAULT_FRICTION, DEFAULT_RESTITUTION),
        (500.0, 0.5, 0.0)
    );
    // The mass a body has: the one given, or its volume at the default density.
    let defaults = Body::default();
    assert_eq!(defaults.mass_kg(1.0), 500.0);
    assert_eq!(defaults.mass_kg(0.125), 62.5);
    assert_eq!(Body::of_mass(20.0).mass_kg(1.0), 20.0);
    assert_eq!(
        (
            defaults.friction_or_default(),
            defaults.restitution_or_default()
        ),
        (0.5, 0.0)
    );
    // Unknown fields and wrong types are refused.
    for bad in [
        r#"{"type":"body","weight_kg":20}"#,
        r#"{"type":"body","lock_rotation":true}"#,
    ] {
        let e = serde_json::from_str::<Component>(bad).unwrap_err();
        assert!(e.to_string().contains("unknown field"), "{bad}: {e}");
    }
    let e = serde_json::from_str::<Component>(r#"{"type":"body","mass_kg":"heavy"}"#).unwrap_err();
    assert!(e.to_string().contains("invalid type"), "{e}");
}

#[test]
fn bad_values_name_the_field_and_the_range() {
    for (mass, needle) in [
        (0.0, "body.mass_kg"),
        (-1.0, "body.mass_kg"),
        (f64::NAN, "body.mass_kg"),
        (f64::INFINITY, "body.mass_kg"),
        (1.0e300, "body.mass_kg"),
        (BODY_MASS_MIN_KG / 2.0, "body.mass_kg"),
        (BODY_MASS_MAX_KG * 2.0, "body.mass_kg"),
    ] {
        let e = refused(vec![
            shape(ShapeKind::Box),
            Component::Body(Body::of_mass(mass)),
        ]);
        assert!(e.contains(needle), "{mass}: {e}");
    }
    for (friction, needle) in [(-0.1, "body.friction"), (f64::NAN, "body.friction")] {
        let e = refused(vec![
            shape(ShapeKind::Box),
            Component::Body(Body {
                friction: Some(friction),
                ..Body::default()
            }),
        ]);
        assert!(e.contains(needle), "{friction}: {e}");
    }
    let e = refused(vec![
        shape(ShapeKind::Box),
        Component::Body(Body {
            friction: Some(BODY_FRICTION_MAX + 0.1),
            ..Body::default()
        }),
    ]);
    assert!(e.contains("body.friction"), "{e}");
    for restitution in [-0.01, 1.01, f64::NAN] {
        let e = refused(vec![
            shape(ShapeKind::Box),
            Component::Body(Body {
                restitution: Some(restitution),
                ..Body::default()
            }),
        ]);
        assert!(e.contains("body.restitution"), "{restitution}: {e}");
    }
    // Every edge value is accepted.
    for mass in [None, Some(BODY_MASS_MIN_KG), Some(BODY_MASS_MAX_KG)] {
        for friction in [None, Some(0.0), Some(BODY_FRICTION_MAX)] {
            for restitution in [None, Some(0.0), Some(1.0)] {
                crate_world(vec![
                    shape(ShapeKind::Box),
                    Component::Body(Body {
                        events: false,
                        events_above_impulse_ns: None,
                        centre_of_mass_offset_m: [0.0; 3],
                        carry: None,
                        mass_kg: mass,
                        friction,
                        restitution,
                    }),
                ])
                .unwrap();
            }
        }
    }
}

#[test]
fn a_body_is_no_character_no_child_and_needs_a_shape_or_a_model() {
    // A character stands upright and moves by its input.
    let e = refused(vec![
        Component::Character(Character::default()),
        Component::Body(Body::default()),
    ]);
    assert!(e.contains("character") && e.contains("rigid body"), "{e}");
    // A child of an instance moves with its parent.
    let mut w = World::new("w", 1);
    w.put_prefab(Prefab {
        id: "tower".into(),
        name: "Tower".into(),
        components: vec![],
        children: vec![crate::PrefabChild {
            name: "Crate".into(),
            offset: [0.0, 4.0, 0.0],
            rotation_y_deg: 0.0,
            prefab: None,
            components: vec![shape(ShapeKind::Box), Component::Body(Body::default())],
        }],
    })
    .unwrap();
    let e = w
        .spawn_prefab("tower", crate::Spawn::default())
        .unwrap_err()
        .to_string();
    assert!(e.contains("parent") && e.contains("free entity"), "{e}");
    // A body is the shape or the model of its entity.
    let e = refused(vec![Component::Body(Body::default())]);
    assert!(e.contains("`shape`") && e.contains("`model`"), "{e}");
    let e = refused(vec![
        Component::Plant(crate::Plant {
            species: "quercus-robur".into(),
            seed: 0,
            growth: 1.0,
            leaf_density_per_m: None,
            felled: None,
        }),
        Component::Body(Body::default()),
    ]);
    assert!(e.contains("`model`"), "{e}");
    // A model without bounds is a body the simulation can build once the host measured it.
    crate_world(vec![
        Component::Model(Model::of("models/crate.glb")),
        Component::Body(Body::default()),
    ])
    .unwrap();
    // Both: the shape is the body (and a model may draw it).
    crate_world(vec![
        shape(ShapeKind::Sphere),
        Component::Model(Model::of("models/ball.glb")),
        Component::Body(Body::default()),
    ])
    .unwrap();
}

#[test]
fn the_default_mass_of_a_shape_must_be_one_a_body_can_have() {
    // A box of 2 mm on a side is 8e-9 m3: 4e-6 kg at the default density, below a gram.
    let tiny = Shape {
        kind: ShapeKind::Box,
        size: [0.002, 0.002, 0.002],
        ..Shape::default()
    };
    let mut w = World::new("w", 1);
    let e = w
        .add_entity(EntityDraft {
            name: "Pin".into(),
            components: vec![
                Component::Shape(tiny.clone()),
                Component::Body(Body::default()),
            ],
            ..EntityDraft::default()
        })
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("body.mass_kg") && e.contains("default density"),
        "{e}"
    );
    // A mass of its own makes it a body.
    w.add_entity(EntityDraft {
        name: "Pin".into(),
        components: vec![
            Component::Shape(tiny),
            Component::Body(Body::of_mass(BODY_MASS_MIN_KG)),
        ],
        ..EntityDraft::default()
    })
    .unwrap();
    // The volume of a shape: a box, a cylinder (as wide as it is round) and a sphere.
    let volume = |components: Vec<Component>| {
        let mut w = World::new("w", 1);
        let id = w
            .add_entity(EntityDraft {
                components,
                ..EntityDraft::default()
            })
            .unwrap();
        w.entity(id).unwrap().body_volume_m3()
    };
    assert_eq!(volume(vec![shape(ShapeKind::Box)]), Some(1.0));
    let pi = core::f64::consts::PI;
    assert_eq!(volume(vec![shape(ShapeKind::Cylinder)]), Some(pi * 0.25));
    // A sphere's `size` is its diameter: a ball of 1 m is 4/3 pi (1/2)^3 m3.
    assert_eq!(volume(vec![shape(ShapeKind::Sphere)]), Some(pi / 6.0));
    assert_eq!(
        volume(vec![Component::Model(Model::of("models/a.glb"))]),
        None
    );
}

#[test]
fn a_body_round_trips_through_the_file_and_belongs_to_its_entity() {
    let mut w = World::from_json(EXAMPLE_PRETTY).unwrap();
    let id = w
        .add_entity(EntityDraft {
            name: "Barrel".into(),
            position: [-3.0, 12.0, 8.0],
            rotation_y_deg: 30.0,
            components: vec![
                shape(ShapeKind::Cylinder),
                Component::Body(Body {
                    events: false,
                    events_above_impulse_ns: None,
                    centre_of_mass_offset_m: [0.0; 3],
                    carry: None,
                    mass_kg: Some(120.0),
                    friction: Some(0.8),
                    restitution: None,
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let text = w.to_json().unwrap();
    assert!(
        text.contains(r#""type": "body""#)
            && text.contains("\"mass_kg\": 120.0")
            && text.contains("\"friction\": 0.8")
            && !text.contains("restitution"),
        "{text}"
    );
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    let e = back.entity(id).unwrap();
    assert_eq!(
        e.body(),
        Some(&Body {
            events: false,
            events_above_impulse_ns: None,
            centre_of_mass_offset_m: [0.0; 3],
            carry: None,
            mass_kg: Some(120.0),
            friction: Some(0.8),
            restitution: None,
        })
    );
    // Replaced in place, never doubled, and taken off without a trace.
    let e = w.entity_mut(id).unwrap();
    e.body_mut().unwrap().mass_kg = Some(80.0);
    assert_eq!(e.components.len(), 2);
    e.set_component(Component::Body(Body::default()));
    assert_eq!(e.components.len(), 2);
    assert_eq!(e.body(), Some(&Body::default()));
    assert!(matches!(
        e.remove_component("body"),
        Some(Component::Body(_))
    ));
    assert!(e.body().is_none());
    // The example world's own crate, given a body, is valid.
    let mut w = World::from_json(EXAMPLE_PRETTY).unwrap();
    w.entity_mut(EntityId(1))
        .unwrap()
        .set_component(Component::Body(Body::of_mass(20.0)));
    w.validate().unwrap();
}

/// A document without bodies prints back exactly as before and keeps its source hash: old
/// worlds keep their text (and so their state hashes).
#[test]
fn an_old_world_keeps_its_file_text_and_its_hash() {
    let w = World::from_json(EXAMPLE_PRETTY).unwrap();
    let text = w.to_json().unwrap();
    assert_eq!(text, EXAMPLE_PRETTY);
    assert!(!text.contains("body"));
    assert_eq!(source_hash(text.as_bytes()), EXAMPLE_SOURCE_HASH);
    let mut with = w.clone();
    with.entity_mut(EntityId(1))
        .unwrap()
        .set_component(Component::Body(Body::default()));
    assert!(with.to_json().unwrap().contains(r#""type": "body""#));
    with.entity_mut(EntityId(1))
        .unwrap()
        .remove_component("body");
    let after = with.to_json().unwrap();
    assert_eq!(after, text);
    assert_eq!(source_hash(after.as_bytes()), EXAMPLE_SOURCE_HASH);
}

/// A prefab of one child: an instance of it has children.
fn table_prefab() -> Prefab {
    Prefab {
        id: "table".into(),
        name: "Table".into(),
        components: vec![shape(ShapeKind::Box)],
        children: vec![crate::PrefabChild {
            name: "Leg".into(),
            offset: [0.0, -0.5, 0.0],
            rotation_y_deg: 0.0,
            prefab: None,
            components: vec![shape(ShapeKind::Box)],
        }],
    }
}

#[test]
fn a_body_rides_its_children_but_no_collider() {
    // A body may have children: while the world plays they ride with it. What a child may be
    // is checked below the first mover above it: no collider (it would be one where the body
    // is moved, and shove it) and no character (its capsule would stand inside it). In a
    // document, in a change of a valid one, from a file, and where a prefab places them.
    let mut w = World::new("w", 1);
    w.put_prefab(table_prefab()).unwrap();
    let table = w.spawn_prefab("table", crate::Spawn::default()).unwrap().id;
    let leg = w.children(table)[0];
    w.validate().unwrap();
    let valid = w.clone();
    w.entity_mut(table)
        .unwrap()
        .set_component(Component::Body(Body::default()));
    // The error is the child's, on its `parent`, and names both: the same sentence a change
    // of a valid world gives.
    let e = w.validate().unwrap_err().to_string();
    assert!(
        e.contains(&format!("entity {table}"))
            && e.contains("collider")
            && e.contains(&format!("entity {leg}: parent is {table}")),
        "{e}"
    );
    let e = w.validate_change(&valid).unwrap_err().to_string();
    assert!(
        e.contains(&format!("entity {table}"))
            && e.contains("collider")
            && e.contains(&format!("entity {leg}")),
        "{e}"
    );
    // With a leg nothing meets, the table is a body above its child: valid, as a document and
    // as a change.
    let mut marker = w.entity(leg).unwrap().shape().cloned().unwrap();
    marker.solid = false;
    w.entity_mut(leg)
        .unwrap()
        .set_component(Component::Shape(marker));
    w.validate().unwrap();
    w.validate_change(&valid).unwrap();
    // The other way round, as a file says it: a solid child under a body. The error is the
    // child's, on its `parent`, and names both.
    let text = r#"{"gamecraft": 1, "next_entity_id": 3, "entities": [
        {"id": 1, "name": "Slab", "components": [{"type": "shape", "kind": "box", "size": [2, 1, 2]}, {"type": "body"}]},
        {"id": 2, "name": "Lid", "position": [0, 1, 0], "parent": 1, "components": [{"type": "shape", "kind": "box", "size": [1, 0.2, 1]}]}
    ]}"#;
    let e = World::from_json(text).unwrap_err().to_string();
    assert!(
        e.contains("entity 2") && e.contains("entity 1") && e.contains("collider"),
        "{e}"
    );
    // A lid nothing meets: a valid document, written again as it reads.
    let text = text.replace(
        r#""size": [1, 0.2, 1]}"#,
        r#""size": [1, 0.2, 1], "solid": false}"#,
    );
    let w = World::from_json(&text).unwrap();
    assert_eq!(w.entity(EntityId(2)).unwrap().parent, Some(EntityId(1)));
    let again = w.to_json().unwrap();
    assert_eq!(World::from_json(&again).unwrap().to_json().unwrap(), again);
    // A character below a rigid body is refused: it rides in a seat, or stands on the body.
    let mut w = World::new("w", 2);
    let slab = w
        .add_entity(EntityDraft {
            name: "Slab".into(),
            components: vec![shape(ShapeKind::Box), Component::Body(Body::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let e = w
        .add_entity_under(
            EntityDraft {
                name: "Rider".into(),
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            },
            slab,
        )
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("no character") && e.contains(&format!("entity {slab}")),
        "{e}"
    );
    assert_eq!(w.entity_count(), 1, "an error adds nothing");
    // A prefab whose instance is a body above a child that holds a collider: nothing is
    // placed, the body being the prefab's or an override's.
    let mut w = World::new("w", 3);
    w.put_prefab(Prefab {
        id: "crate".into(),
        name: "Crate".into(),
        components: vec![shape(ShapeKind::Box), Component::Body(Body::default())],
        children: vec![crate::PrefabChild {
            name: "Lid".into(),
            offset: [0.0, 0.6, 0.0],
            rotation_y_deg: 0.0,
            prefab: None,
            components: vec![shape(ShapeKind::Box)],
        }],
    })
    .unwrap();
    let e = w
        .spawn_prefab("crate", crate::Spawn::default())
        .unwrap_err()
        .to_string();
    assert!(e.contains("children") && e.contains("collider"), "{e}");
    assert_eq!(w.entity_count(), 0, "all or nothing");
    assert_eq!(w.next_entity_id(), EntityId(1));
    w.put_prefab(table_prefab()).unwrap();
    let spawn = crate::Spawn {
        overrides: vec![Component::Body(Body::default())],
        ..crate::Spawn::default()
    };
    let e = w.spawn_prefab("table", spawn).unwrap_err().to_string();
    assert!(e.contains("children") && e.contains("collider"), "{e}");
    assert_eq!(w.entity_count(), 0, "all or nothing");
    assert_eq!(w.next_entity_id(), EntityId(1));
    // A child nothing meets: the crate is a body above its lid, a valid document that reads
    // back as it was written.
    w.put_prefab(Prefab {
        id: "crate_open".into(),
        name: "Crate".into(),
        components: vec![shape(ShapeKind::Box), Component::Body(Body::default())],
        children: vec![crate::PrefabChild {
            name: "Lid".into(),
            offset: [0.0, 0.6, 0.0],
            rotation_y_deg: 0.0,
            prefab: None,
            components: vec![Component::Shape(Shape {
                solid: false,
                ..Shape::default()
            })],
        }],
    })
    .unwrap();
    let placed = w
        .spawn_prefab("crate_open", crate::Spawn::default())
        .unwrap();
    assert_eq!(placed.children.len(), 1);
    w.validate().unwrap();
    let text = w.to_json().unwrap();
    assert_eq!(World::from_json(&text).unwrap().to_json().unwrap(), text);
}

#[test]
fn the_volume_of_a_body_is_its_colliders_volume_one_way() {
    // The document's check of a body's default mass and the simulation's body take the
    // volume from one place: the collider of the shape ([`ShapeCollider`]), so they agree
    // to the bit. (Over the valid ranges the two sums of before never differed either: a
    // probe of 400 060 sizes and scales found no difference, as halves and doubles are
    // exact; now it cannot, by construction.) The centre of the collider is the middle of
    // the entity's height, and a ball's its radius.
    let cases: [(ShapeKind, &[[f64; 3]]); 3] = [
        (
            ShapeKind::Box,
            &[[1.0; 3], [2.0, 0.5, 3.0], [0.001, 10_000.0, 7.0]],
        ),
        (
            ShapeKind::Cylinder,
            &[[1.0; 3], [2.0, 0.5, 2.0], [0.25, 100.0, 0.25]],
        ),
        (ShapeKind::Sphere, &[[1.0; 3], [0.002; 3], [300.0; 3]]),
    ];
    for (kind, sizes) in cases {
        for scale in [
            Scale::ONE,
            Scale::uniform(2.0),
            Scale::per_axis(0.5, 3.0, 0.001),
            Scale::per_axis(1000.0, 0.001, 10.0),
        ] {
            for size in sizes {
                let shape = Shape {
                    kind,
                    size: *size,
                    ..Shape::default()
                };
                let mut w = World::new("w", 1);
                let id = w
                    .add_entity(EntityDraft {
                        components: vec![Component::Shape(shape.clone())],
                        scale,
                        ..EntityDraft::default()
                    })
                    .unwrap();
                let entity = w.entity(id).unwrap();
                let (collider, at) = ShapeCollider::of(&shape, scale);
                let volume = collider.volume_m3();
                assert!(volume.is_finite() && volume > 0.0, "{kind:?} {volume}");
                assert_eq!(
                    entity.body_volume_m3(),
                    Some(volume),
                    "{kind:?} {size:?} {scale:?}"
                );
                let height = scale.y * size[1];
                let round = scale.middle() * size[0];
                let expected = if kind == ShapeKind::Sphere {
                    round
                } else {
                    height
                };
                assert_eq!(
                    at,
                    [0.0, expected / 2.0, 0.0],
                    "{kind:?} {size:?} {scale:?}"
                );
                assert_eq!((at[0], at[2]), (0.0, 0.0));
                w.validate().unwrap();
            }
        }
    }
    // A model has no volume here: the bounds of its asset are the host's to hand over.
    let mut w = World::new("w", 1);
    let id = w
        .add_entity(EntityDraft {
            components: vec![Component::Model(Model::of("models/crate.glb"))],
            ..EntityDraft::default()
        })
        .unwrap();
    assert_eq!(w.entity(id).unwrap().body_volume_m3(), None);
}

#[test]
fn a_centre_of_mass_offset_is_written_only_when_it_moves_something_and_is_checked_by_name() {
    use crate::limits::BODY_CENTRE_OFFSET_MAX_M;
    // Left out and zero are the same body, and neither is written.
    let zero: Component =
        serde_json::from_str(r#"{"type":"body","centre_of_mass_offset_m":[0.0,0.0,0.0]}"#).unwrap();
    assert_eq!(zero, Component::Body(Body::default()));
    assert_eq!(serde_json::to_string(&zero).unwrap(), r#"{"type":"body"}"#);
    // An offset round-trips, after the fields a body already had.
    let text = r#"{"type":"body","mass_kg":1200.0,"centre_of_mass_offset_m":[0.0,-0.3,0.25]}"#;
    let lowered: Component = serde_json::from_str(text).unwrap();
    assert_eq!(
        lowered,
        Component::Body(Body {
            centre_of_mass_offset_m: [0.0, -0.3, 0.25],
            ..Body::of_mass(1200.0)
        })
    );
    assert_eq!(serde_json::to_string(&lowered).unwrap(), text);
    crate_world(vec![shape(ShapeKind::Box), lowered]).unwrap();
    // Two numbers, or words, are not an offset.
    for bad in [
        r#"{"type":"body","centre_of_mass_offset_m":[0.0,1.0]}"#,
        r#"{"type":"body","centre_of_mass_offset_m":"low"}"#,
    ] {
        assert!(serde_json::from_str::<Component>(bad).is_err(), "{bad}");
    }
    // Each number is finite and within the most an offset is, and the error names it.
    for (axis, bad) in [
        (0, f64::NAN),
        (1, f64::INFINITY),
        (2, f64::NEG_INFINITY),
        (0, BODY_CENTRE_OFFSET_MAX_M + 0.5),
        (1, -BODY_CENTRE_OFFSET_MAX_M - 0.5),
        (2, 1.0e300),
    ] {
        let mut offset = [0.0; 3];
        offset[axis] = bad;
        let e = refused(vec![
            shape(ShapeKind::Box),
            Component::Body(Body {
                centre_of_mass_offset_m: offset,
                ..Body::default()
            }),
        ]);
        assert!(
            e.contains(&format!("body.centre_of_mass_offset_m[{axis}]"))
                && e.contains("-100 to 100"),
            "{offset:?}: {e}"
        );
    }
    for edge in [-BODY_CENTRE_OFFSET_MAX_M, BODY_CENTRE_OFFSET_MAX_M] {
        crate_world(vec![
            shape(ShapeKind::Box),
            Component::Body(Body {
                centre_of_mass_offset_m: [edge, 0.0, edge],
                ..Body::default()
            }),
        ])
        .unwrap();
    }
}

#[test]
fn a_body_says_how_it_is_carried_written_only_when_set_and_the_default_is_by_what_it_is() {
    use crate::CarryStyle;
    use crate::limits::{CARRY_ONE_HAND_MAX_KG, CARRY_ONE_HAND_MAX_M};
    // Left out is the same body as before the field existed, and nothing is written.
    let plain: Component = serde_json::from_str(r#"{"type":"body","mass_kg":1.0}"#).unwrap();
    assert_eq!(
        plain,
        Component::Body(Body {
            mass_kg: Some(1.0),
            ..Body::default()
        })
    );
    assert_eq!(
        serde_json::to_string(&plain).unwrap(),
        r#"{"type":"body","mass_kg":1.0}"#
    );
    // Both ways read and write by name.
    for (text, style) in [
        ("one_hand", CarryStyle::OneHand),
        ("two_hands", CarryStyle::TwoHands),
    ] {
        let c: Component =
            serde_json::from_str(&format!(r#"{{"type":"body","carry":"{text}"}}"#)).unwrap();
        assert_eq!(
            c,
            Component::Body(Body {
                carry: Some(style),
                ..Body::default()
            })
        );
        assert!(
            serde_json::to_string(&c)
                .unwrap()
                .contains(&format!(r#""carry":"{text}""#))
        );
        assert_eq!(style.name(), text);
        assert_eq!(CarryStyle::of_name(text), Some(style));
    }
    assert_eq!(CarryStyle::of_name("teeth"), None);
    // A word that is not a way to carry is refused, naming what is.
    let e = serde_json::from_str::<Component>(r#"{"type":"body","carry":"teeth"}"#)
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("unknown variant `teeth`")
            && e.contains("`one_hand`")
            && e.contains("`two_hands`"),
        "{e}"
    );
    // The default: one hand for a light, small body, both hands for anything else, at the
    // edges included; a number that is not a way is both hands.
    assert_eq!(CarryStyle::by_default(1.0, 0.08), CarryStyle::OneHand);
    assert_eq!(
        CarryStyle::by_default(CARRY_ONE_HAND_MAX_KG, CARRY_ONE_HAND_MAX_M),
        CarryStyle::OneHand
    );
    assert_eq!(CarryStyle::by_default(16.0, 0.3), CarryStyle::TwoHands);
    assert_eq!(
        CarryStyle::by_default(CARRY_ONE_HAND_MAX_KG + 0.1, 0.08),
        CarryStyle::TwoHands
    );
    assert_eq!(
        CarryStyle::by_default(1.0, CARRY_ONE_HAND_MAX_M + 0.001),
        CarryStyle::TwoHands
    );
    assert_eq!(CarryStyle::by_default(f64::NAN, 0.08), CarryStyle::TwoHands);
    assert_eq!(CarryStyle::by_default(1.0, f64::NAN), CarryStyle::TwoHands);
    assert_eq!(CarryStyle::by_default(-1.0, 0.08), CarryStyle::TwoHands);
    // What the body says stands over the default.
    let says = Body {
        carry: Some(CarryStyle::OneHand),
        ..Body::default()
    };
    assert_eq!(says.carry_style(16.0, 0.3), CarryStyle::OneHand);
    assert_eq!(Body::default().carry_style(16.0, 0.3), CarryStyle::TwoHands);
}
