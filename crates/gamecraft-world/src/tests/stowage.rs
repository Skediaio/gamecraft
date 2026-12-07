//! Items and containers: validation naming the field, the stow rules in their order, mass sums,
//! the placement index against a walk of the world, the remove cascade and the file format.

use crate::{
    Component, Container, EntityDraft, EntityId, Item, MassNotes, NESTING_MAX, Reason, Slot,
    StowError, World,
};

fn item(mass: f64, volume: f64, tags: &[&str]) -> Component {
    Component::Item(Item {
        mass_kg: mass,
        volume_l: volume,
        tags: tags.iter().map(|t| (*t).to_owned()).collect(),
        ..Item::default()
    })
}

fn slot(name: &str) -> Slot {
    Slot::named(name)
}

fn add(w: &mut World, name: &str, components: Vec<Component>) -> EntityId {
    w.add_entity(EntityDraft {
        name: name.into(),
        components,
        ..EntityDraft::default()
    })
    .unwrap()
}

fn holder(w: &mut World, name: &str, slots: Vec<Slot>) -> EntityId {
    add(
        w,
        name,
        vec![Component::Container(Container {
            slots,
            ..Container::default()
        })],
    )
}

fn reason(e: StowError) -> Reason {
    match e {
        StowError::Refused(r) => r.reason,
        StowError::Bad(m) => panic!("bad request: {m}"),
    }
}

#[test]
fn bad_values_name_the_field() {
    let mut w = World::new("w", 1);
    for (c, field) in [
        (item(-1.0, 0.0, &[]), "item.mass_kg"),
        (item(0.0, f64::NAN, &[]), "item.volume_l"),
        (item(0.0, 0.0, &["Bad"]), "item.tags[0]"),
    ] {
        let e = w
            .add_entity(EntityDraft {
                name: "x".into(),
                components: vec![c],
                ..EntityDraft::default()
            })
            .unwrap_err()
            .to_string();
        assert!(e.contains(field), "{e}");
    }
    assert!(w.entities().next().is_none(), "nothing was added");
}

#[test]
fn an_item_starts_folded_unless_it_says_otherwise_and_writes_it_only_when_set() {
    // The engine's default: a container item's slots are folded on the inventory screen.
    let plain = Item {
        mass_kg: 1.0,
        volume_l: 1.0,
        ..Item::default()
    };
    assert!(plain.folds_at_start());
    let shown = |starts_folded: Option<bool>| {
        let c = Item {
            starts_folded,
            ..plain.clone()
        };
        (c.folds_at_start(), serde_json::to_value(&c).unwrap())
    };
    // Left out, the field is not written: a world without it reads and saves as before.
    let (folded, json) = shown(None);
    assert!(folded && json.get("starts_folded").is_none(), "{json}");
    let (folded, json) = shown(Some(false));
    assert!(
        !folded && json["starts_folded"] == serde_json::json!(false),
        "{json}"
    );
    assert!(shown(Some(true)).0);
    // What is not a boolean is refused.
    assert!(
        serde_json::from_value::<Item>(serde_json::json!({"starts_folded": "yes"}))
            .unwrap_err()
            .to_string()
            .contains("boolean")
    );
}

#[test]
fn the_rules_come_in_order_and_refuse_without_changing_anything() {
    let mut w = World::new("w", 1);
    let bag = holder(&mut w, "bag", vec![slot("in")]);
    // A bag that is also an item, to nest.
    let inner = add(
        &mut w,
        "inner",
        vec![
            item(0.1, 1.0, &["bag"]),
            Component::Container(Container {
                slots: vec![slot("in")],
                ..Container::default()
            }),
        ],
    );
    w.stow(inner, bag, "in").unwrap();
    // The cycle: the bag into the inner bag, which lies in the bag.
    let bag_item = add(
        &mut w,
        "outer",
        vec![
            item(0.1, 1.0, &["bag"]),
            Component::Container(Container {
                slots: vec![slot("in")],
                ..Container::default()
            }),
        ],
    );
    let e = w.stow(bag_item, bag_item, "in").unwrap_err();
    assert_eq!(reason(e), Reason::Cycle);
    let before = w.clone();
    let e = w.stow(inner, inner, "in").unwrap_err();
    assert_eq!(reason(e), Reason::Cycle);
    assert_eq!(w, before);
    // Nesting is bounded.
    let mut at = bag_item;
    let mut made = vec![bag_item];
    for _ in 0..NESTING_MAX {
        let next = add(
            &mut w,
            "n",
            vec![
                item(0.0, 0.0, &[]),
                Component::Container(Container {
                    slots: vec![slot("in")],
                    ..Container::default()
                }),
            ],
        );
        match w.stow(next, at, "in") {
            Ok(_) => {
                made.push(next);
                at = next;
            }
            Err(e) => {
                assert_eq!(reason(e), Reason::TooDeep);
                break;
            }
        }
    }
    assert!(made.len() <= NESTING_MAX, "{}", made.len());
    assert_eq!(w.container_depth(at), Some(made.len()));
}

#[test]
fn mass_is_summed_in_slot_order_and_the_placement_matches_a_walk() {
    let mut w = World::new("w", 1);
    let c = holder(&mut w, "c", vec![slot("a"), slot("b")]);
    let one = add(&mut w, "one", vec![item(0.1, 0.0, &[])]);
    let two = add(&mut w, "two", vec![item(0.2, 0.0, &[])]);
    let three = add(&mut w, "three", vec![item(0.3, 0.0, &[])]);
    w.stow(one, c, "b").unwrap();
    w.stow(two, c, "a").unwrap();
    w.stow(three, c, "a").unwrap();
    // Slot a first (0.2 + 0.3), then slot b (0.1).
    let mass = w.carried_mass_kg(c, &mut MassNotes::default());
    assert_eq!(mass, (0.0 + 0.2 + 0.3) + 0.1);
    // The derived placement agrees with the slots.
    let mut walked: Vec<EntityId> = Vec::new();
    for e in w.entities() {
        if let Some(k) = e.container() {
            walked.extend(k.items());
        }
    }
    walked.sort();
    assert_eq!(w.stowed_ids(), walked);
    assert_eq!(w.inside(three).unwrap().index, 1);
    // Taking one out of its slot re-indexes the rest and puts nothing twice.
    assert!(w.unstow(two));
    assert_eq!(w.inside(three).unwrap().index, 0);
    assert!(!w.is_stowed(two));
}

#[test]
fn removing_a_container_takes_its_items_and_an_item_leaves_its_slot() {
    let mut w = World::new("w", 1);
    let c = holder(&mut w, "c", vec![slot("a")]);
    let a = add(&mut w, "a", vec![item(1.0, 0.0, &[])]);
    let b = add(&mut w, "b", vec![item(1.0, 0.0, &[])]);
    w.stow(a, c, "a").unwrap();
    w.stow(b, c, "a").unwrap();
    w.remove_entity(a).unwrap();
    assert_eq!(w.entity(c).unwrap().container().unwrap().items().count(), 1);
    w.validate().unwrap();
    w.remove_entity(c).unwrap();
    assert!(w.entity(b).is_none());
    assert!(w.stowed_ids().is_empty());
}

#[test]
fn placement_survives_the_file_format() {
    let mut w = World::new("w", 1);
    let c = holder(&mut w, "c", vec![slot("a")]);
    let a = add(&mut w, "a", vec![item(1.0, 0.0, &[])]);
    w.stow(a, c, "a").unwrap();
    let text = w.to_json().unwrap();
    let back = World::from_json(&text).unwrap();
    assert_eq!(back.inside(a), w.inside(a));
    assert_eq!(back.to_json().unwrap(), text);
}

#[test]
fn what_is_mounted_on_an_item_s_model_weighs_with_it() {
    // A rifle of 4 kg with a suppressor of 0.6 kg and, on the suppressor's model, nothing
    // that weighs: the slot holds 4.6 kg of it, and a plain item of 1 kg beside it 5.6.
    let mut w = World::new("w", 1);
    let c = holder(&mut w, "c", vec![slot("a"), slot("b")]);
    let rifle = add(
        &mut w,
        "rifle",
        vec![
            item(4.0, 0.0, &[]),
            Component::Model(crate::Model {
                attachments: vec![crate::attachments::Attachment::with_body(
                    "muzzle",
                    "models/suppressor.glb",
                    crate::attachments::AttachmentCollider::of([0.04, 0.04, 0.3]),
                    0.6,
                )],
                ..crate::Model::of("models/rifle.glb")
            }),
        ],
    );
    let plain = add(&mut w, "plain", vec![item(1.0, 0.0, &[])]);
    w.stow(rifle, c, "a").unwrap();
    w.stow(plain, c, "b").unwrap();
    let mass = w.carried_mass_kg(c, &mut MassNotes::default());
    assert!((mass - 5.6).abs() < 1e-12, "{mass}");
    // A model whose attachments declare no mass weighs nothing more: the sum is what it was.
    let bare = add(
        &mut w,
        "bare",
        vec![
            item(2.0, 0.0, &[]),
            Component::Model(crate::Model {
                attachments: vec![crate::attachments::Attachment::new(
                    "muzzle",
                    "models/suppressor.glb",
                )],
                ..crate::Model::of("models/rifle.glb")
            }),
        ],
    );
    assert_eq!(
        w.carried_mass_kg(bare, &mut MassNotes::default()),
        2.0,
        "to the bit"
    );
}
