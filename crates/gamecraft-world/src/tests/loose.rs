//! A dropped or thrown item (`docs/design/inventory.md`, *A dropped item falls*) at the level
//! of the document: the cube an item is as a body, a throw as a transfer (planned, landed,
//! checked), the weight a character passes an item under, an item in a slot losing its `body`,
//! a body on an item weighing the item, a jointed item refused every transfer, and the events
//! a script can wait for.

use crate::joint::Fixed;
use crate::{
    Body, Character, Component, Container, EntityDraft, EntityId, ITEM_BOX_MAX_M, ITEM_BOX_MIN_M,
    Item, ItemThrow, Joint, JointKind, LOOSE_PASS_OVER_DEFAULT_KG, LOOSE_PASS_OVER_MAX_KG, Layers,
    LooseItems, Reason, Scale, ShapeCollider, Slot, StowError, TransferKind, TransferRequest, When,
    World, item_collider,
};
use serde_json::json;

fn item(mass_kg: f64, volume_l: f64) -> Component {
    Component::Item(Item {
        mass_kg,
        volume_l,
        ..Item::default()
    })
}

fn add(w: &mut World, name: &str, components: Vec<Component>) -> EntityId {
    w.add_entity(EntityDraft {
        name: name.into(),
        components,
        ..EntityDraft::default()
    })
    .unwrap()
}

/// A world with the `Marine` (a character with a `hands` slot and an `other` slot) holding a
/// magazine in its hands.
fn marine_with_magazine() -> (World, EntityId, EntityId) {
    let mut w = World::new("w", 1);
    let marine = add(
        &mut w,
        "Marine",
        vec![
            Component::Character(Character::default()),
            Component::Container(Container {
                slots: vec![Slot::named("hands"), Slot::named("other")],
                ..Container::default()
            }),
        ],
    );
    let mag = add(&mut w, "Magazine", vec![item(0.5, 0.25)]);
    w.stow(mag, marine, "hands").unwrap();
    (w, marine, mag)
}

fn throw(
    who: EntityId,
    mag: EntityId,
    speed_mps: f64,
    toward: Option<[f64; 3]>,
) -> TransferRequest<'static> {
    TransferRequest {
        who,
        kind: TransferKind::Throw,
        item: mag,
        to: None,
        count: None,
        at: None,
        throw: Some(ItemThrow { speed_mps, toward }),
    }
}

fn reason(e: StowError) -> Reason {
    match e {
        StowError::Refused(r) => r.reason,
        StowError::Bad(m) => panic!("bad request: {m}"),
    }
}

fn magazine(volume_l: f64) -> Item {
    Item {
        volume_l,
        ..Item::default()
    }
}

#[test]
fn an_item_is_the_cube_of_its_volume_as_a_body() {
    let (collider, at) = item_collider(&magazine(0.25), Scale::ONE);
    let ShapeCollider::Cuboid { half } = collider else {
        panic!("not a box: {collider:?}");
    };
    let side = half[0] * 2.0;
    assert!((side * side * side - 0.25e-3).abs() < 1e-15, "{side}");
    assert_eq!(half, [side / 2.0; 3], "a cube");
    assert_eq!(at, [0.0, side / 2.0, 0.0], "standing on the entity's base");
    assert!((collider.volume_m3() - 0.25e-3).abs() < 1e-15);
    // No volume, or one that is not a number: the least cube.
    for litres in [0.0, -1.0, f64::NAN] {
        let (collider, at) = item_collider(&magazine(litres), Scale::ONE);
        assert_eq!(
            collider,
            ShapeCollider::Cuboid {
                half: [ITEM_BOX_MIN_M / 2.0; 3]
            }
        );
        assert_eq!(at, [0.0, ITEM_BOX_MIN_M / 2.0, 0.0]);
    }
    // A huge one: the most.
    let (collider, at) = item_collider(&magazine(1.0e6), Scale::ONE);
    assert_eq!(
        collider,
        ShapeCollider::Cuboid {
            half: [ITEM_BOX_MAX_M / 2.0; 3]
        }
    );
    assert_eq!(at, [0.0, ITEM_BOX_MAX_M / 2.0, 0.0]);
    // Sized by the entity's scale.
    let (collider, at) = item_collider(
        &magazine(0.25),
        Scale {
            x: 2.0,
            y: 3.0,
            z: 2.0,
        },
    );
    assert_eq!(
        collider,
        ShapeCollider::Cuboid {
            half: [side, 1.5 * side, side]
        }
    );
    assert_eq!(at, [0.0, 1.5 * side, 0.0]);
}

#[test]
fn a_throw_is_a_transfer_with_a_speed_and_a_point_it_goes_by() {
    let (mut w, marine, mag) = marine_with_magazine();
    let planned = w
        .plan_transfer(
            &throw(marine, mag, 10.0, Some([0.0, 1.2, -8.0])),
            100,
            1.0 / 60.0,
        )
        .unwrap();
    assert_eq!(planned.kind, TransferKind::Throw);
    assert_eq!(planned.speed_mps, Some(10.0));
    assert_eq!(planned.toward, Some([0.0, 1.2, -8.0]));
    assert!(planned.to.is_none() && planned.at.is_none(), "{planned:?}");
    assert!(planned.done_tick > 100, "it takes the slot's access time");
    w.push_transfer(marine, planned).unwrap();
    w.validate().unwrap();
    // As the document writes it: the kind, the speed and the point.
    let text = w.to_json_unchecked().unwrap();
    assert!(text.contains("\"throw\""), "{text}");
    assert!(text.contains("speed_mps"), "{text}");
    assert!(text.contains("10.0"), "{text}");
    assert!(text.contains("-8.0"), "{text}");
    // Without a speed there is no throw.
    {
        let (w, marine, mag) = marine_with_magazine();
        let mut without = throw(marine, mag, 10.0, None);
        without.throw = None;
        match w.plan_transfer(&without, 100, 1.0 / 60.0) {
            Err(StowError::Bad(m)) if m.contains("speed_mps") => {}
            other => panic!("without a speed: {other:?}"),
        }
    }
    // One out of range, or a point that is not a place, is refused by name when the world is
    // checked.
    for (speed, toward, field) in [
        (0.05, None, "speed_mps"),
        (61.0, None, "speed_mps"),
        (f64::NAN, None, "speed_mps"),
        (10.0, Some([0.0, f64::NAN, 0.0]), "toward"),
    ] {
        let (mut w, marine, mag) = marine_with_magazine();
        let planned = w
            .plan_transfer(&throw(marine, mag, speed, toward), 0, 1.0 / 60.0)
            .unwrap();
        w.push_transfer(marine, planned).unwrap();
        let e = w.validate().unwrap_err().to_string();
        assert!(e.contains(field), "`{field}`: {e}");
    }
}

#[test]
fn a_throw_lands_out_of_the_slot_at_the_characters_feet() {
    let (mut w, marine, mag) = marine_with_magazine();
    let marine_at = w.entity_mut(marine).unwrap();
    marine_at.position = [3.0, 0.0, -2.0];
    marine_at.rotation_y_deg = 90.0;
    w.entity_mut(mag).unwrap().pitch_deg = 12.0;
    let transfer = w
        .plan_transfer(&throw(marine, mag, 10.0, None), 0, 1.0 / 60.0)
        .unwrap();
    let applied = w.apply_transfer(marine, &transfer).unwrap();
    assert_eq!(applied.item, mag);
    assert!(applied.to.is_none());
    assert_eq!(applied.position, Some([3.0, 0.0, -2.0]));
    let entity = w.entity(mag).unwrap();
    assert!(w.inside(mag).is_none(), "out of the slot");
    assert_eq!(
        entity.position,
        [3.0, 0.0, -2.0],
        "where the character stands"
    );
    assert_eq!(entity.pitch_deg, 0.0);
    assert_eq!(entity.roll_deg, 0.0);
    assert!(entity.body().is_none(), "the simulation gives it its body");
    w.validate().unwrap();
}

#[test]
fn a_drop_and_a_throw_release_and_a_pick_up_or_a_move_does_not() {
    assert!(TransferKind::Drop.releases());
    assert!(TransferKind::Throw.releases());
    assert!(!TransferKind::Pickup.releases());
    assert!(!TransferKind::Move.releases());
    assert_eq!(TransferKind::Throw.name(), "throw");
}

#[test]
fn an_item_in_a_slot_is_no_rigid_body() {
    let mut w = World::new("w", 1);
    let locker = add(
        &mut w,
        "Locker",
        vec![Component::Container(Container {
            slots: vec![Slot::named("shelf")],
            ..Container::default()
        })],
    );
    let mag = add(
        &mut w,
        "Magazine",
        vec![item(0.5, 0.25), Component::Body(Body::of_mass(0.5))],
    );
    // On the ground an item may be a body.
    w.validate().unwrap();
    w.stow(mag, locker, "shelf").unwrap();
    assert!(
        w.entity(mag).unwrap().body().is_none(),
        "the body went with the slot"
    );
    w.validate().unwrap();
    // A body put back on it is refused by name.
    w.entity_mut(mag)
        .unwrap()
        .set_component(Component::Body(Body::default()));
    let e = w.validate().unwrap_err().to_string();
    assert!(e.contains("not a rigid body"), "{e}");
    assert!(e.contains(r#""body""#), "{e}");
    assert!(e.contains("shelf"), "{e}");
}

#[test]
fn a_body_on_an_item_without_a_mass_weighs_the_item() {
    let mut w = World::new("w", 1);
    add(
        &mut w,
        "Case",
        vec![item(6.0, 1.0), Component::Body(Body::default())],
    );
    // 6 kg in a litre: 6,000 kg a cubic metre, far from the default density, and in range.
    w.validate().unwrap();
    let e = w
        .add_entity(EntityDraft {
            name: "Feather".into(),
            components: vec![item(0.0, 1.0), Component::Body(Body::default())],
            ..EntityDraft::default()
        })
        .unwrap_err()
        .to_string();
    assert!(e.contains("what the item weighs"), "{e}");
    assert!(e.contains("body.mass_kg"), "{e}");
}

#[test]
fn a_jointed_item_is_refused_every_transfer() {
    let joint = || {
        Component::Joint(Joint {
            anchor: [0.0, 0.0, 0.0],
            ..Joint::to_world(JointKind::Fixed(Fixed::default()))
        })
    };
    // In a slot: a move, a drop and a throw.
    let (mut w, marine, mag) = marine_with_magazine();
    w.entity_mut(mag).unwrap().set_component(joint());
    for kind in [TransferKind::Move, TransferKind::Drop] {
        let request = TransferRequest {
            who: marine,
            kind,
            item: mag,
            to: (kind == TransferKind::Move).then_some((marine, "other")),
            count: None,
            at: (kind == TransferKind::Drop).then_some([0.0, 0.0, -0.8]),
            throw: None,
        };
        let e = w.plan_transfer(&request, 0, 1.0 / 60.0).unwrap_err();
        assert_eq!(reason(e), Reason::Attached, "{kind:?}");
    }
    assert_eq!(
        reason(
            w.plan_transfer(&throw(marine, mag, 10.0, None), 0, 1.0 / 60.0)
                .unwrap_err()
        ),
        Reason::Attached
    );
    // On the ground: a pick up.
    let (mut w, marine, _) = marine_with_magazine();
    let tool = add(&mut w, "Tool", vec![item(1.0, 1.0)]);
    w.entity_mut(tool).unwrap().set_component(joint());
    let request = TransferRequest {
        who: marine,
        kind: TransferKind::Pickup,
        item: tool,
        to: None,
        count: None,
        at: None,
        throw: None,
    };
    assert_eq!(
        reason(w.plan_transfer(&request, 0, 1.0 / 60.0).unwrap_err()),
        Reason::Attached
    );
    assert_eq!(Reason::Attached.name(), "attached");
}

#[test]
fn the_weight_a_character_passes_an_item_under_is_data() {
    let mut w = World::new("w", 1);
    assert_eq!(w.pass_over_kg(), LOOSE_PASS_OVER_DEFAULT_KG);
    assert_eq!(LOOSE_PASS_OVER_DEFAULT_KG, 5.0);
    assert_eq!(LOOSE_PASS_OVER_MAX_KG, 100.0);
    for good in [0.0, 20.0, LOOSE_PASS_OVER_MAX_KG] {
        w.physics = Some(Layers {
            layers: Vec::new(),
            loose_items: Some(LooseItems { pass_over_kg: good }),
            felling: None,
        });
        w.validate().unwrap();
        assert_eq!(w.pass_over_kg(), good);
    }
    // The layers may name some and set the limit.
    w.physics = Some(Layers {
        layers: vec!["props".to_owned()],
        loose_items: Some(LooseItems { pass_over_kg: 20.0 }),
        felling: None,
    });
    w.validate().unwrap();
    let text = w.to_json_unchecked().unwrap();
    assert!(text.contains("loose_items"), "{text}");
    assert!(text.contains("pass_over_kg"), "{text}");
    for bad in [-1.0, 100.5, f64::NAN] {
        w.physics = Some(Layers {
            layers: Vec::new(),
            loose_items: Some(LooseItems { pass_over_kg: bad }),
            felling: None,
        });
        let e = w.validate().unwrap_err().to_string();
        assert!(e.contains("physics.loose_items.pass_over_kg"), "{bad}: {e}");
    }
    // As a document says it.
    let text = r#"{"gamecraft": 1, "name": "w", "seed": 1,
        "physics": {"layers": ["props"], "loose_items": {"pass_over_kg": 12.0}}}"#;
    let w = World::from_json(text).unwrap();
    assert_eq!(w.pass_over_kg(), 12.0);
    assert_eq!(
        w.physics.as_ref().map(|l| l.layers.clone()),
        Some(vec!["props".to_owned()])
    );
}

#[test]
fn a_script_can_wait_for_a_throw_and_for_a_landing() {
    for event in ["item_dropped", "item_thrown", "item_landed"] {
        let when: When =
            serde_json::from_value(json!({"event": event, "item": 7, "who": "Marine"})).unwrap();
        assert_eq!(when.event(), event);
        assert!(when.has_who());
        assert_eq!(
            serde_json::to_value(&when).unwrap(),
            json!({"event": event, "item": "7", "who": "Marine"}),
            "written as it was read, an id as a name"
        );
    }
    let when: When = serde_json::from_value(json!({"event": "item_landed"})).unwrap();
    assert!(matches!(
        when,
        When::ItemLanded {
            item: None,
            who: None
        }
    ));
}
