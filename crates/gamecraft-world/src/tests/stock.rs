//! Endless stock (`docs/design/inventory.md`, *Endless stock*) at the level of the document:
//! `stock` is written only when it is not the default; taking an item out of an endless
//! container copies it and everything it holds while the original stays; a limited container
//! still moves; a copy over its cap is refused naming the item and changes nothing; and the
//! hostile cases (a loop, an item removed under a transfer, a full target) refuse.

use crate::{
    Character, Component, Container, EntityDraft, EntityId, Item, Prefab, Reason,
    STOCK_COPY_MAX_ENTITIES, Slot, Spawn, Stock, StowError, Taken, TransferKind, TransferRequest,
    World,
};
use serde_json::json;

fn item(mass_kg: f64, tags: &[&str]) -> Component {
    Component::Item(Item {
        mass_kg,
        volume_l: 0.0,
        tags: tags.iter().map(|t| (*t).to_owned()).collect(),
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

/// A container named `name` with `slots` and the stock `stock`.
fn holder(w: &mut World, name: &str, stock: Stock, slots: Vec<Slot>) -> EntityId {
    add(
        w,
        name,
        vec![Component::Container(Container {
            slots,
            stock,
            ..Container::default()
        })],
    )
}

/// An endless crate with one slot `in` that takes anything, and a marine with a slot `hands`.
fn crate_and_marine() -> (World, EntityId, EntityId) {
    let mut w = World::new("w", 1);
    // Lootable, as a crate the game master places is: the marine may take from it.
    let endless = add(
        &mut w,
        "Crate",
        vec![Component::Container(Container {
            slots: vec![Slot::named("in")],
            stock: Stock::Endless,
            lootable: Some(crate::Lootable::Always),
            ..Container::default()
        })],
    );
    let marine = add(
        &mut w,
        "Marine",
        vec![
            Component::Character(Character::default()),
            Component::Container(Container {
                slots: vec![Slot::named("hands")],
                ..Container::default()
            }),
        ],
    );
    // A step from the crate, well within its 2 m reach.
    w.entity_mut(marine).unwrap().position = [0.5, 0.0, 0.0];
    (w, endless, marine)
}

/// An item with a slot `in` whose stock is endless.
fn endless_item(w: &mut World, name: &str, tags: &[&str]) -> EntityId {
    add(
        w,
        name,
        vec![
            item(1.0, tags),
            Component::Container(Container {
                slots: vec![Slot::named("in")],
                stock: Stock::Endless,
                ..Container::default()
            }),
        ],
    )
}

/// A kit (an item with a slot `in`) holding a pouch (an item with a slot `in`) that holds a
/// magazine: three entities, the tree a copy is of.
fn kit_with_pouch(w: &mut World) -> EntityId {
    let mag = add(w, "Mag", vec![item(0.1, &["magazine"])]);
    let pouch = add(
        w,
        "Pouch",
        vec![
            item(0.5, &["pouch"]),
            Component::Container(Container {
                slots: vec![Slot::named("in")],
                ..Container::default()
            }),
        ],
    );
    w.stow(mag, pouch, "in").unwrap();
    let kit = add(
        w,
        "Kit",
        vec![
            item(1.0, &["kit"]),
            Component::Container(Container {
                slots: vec![Slot::named("in")],
                ..Container::default()
            }),
        ],
    );
    w.stow(pouch, kit, "in").unwrap();
    kit
}

fn reason(e: StowError) -> Reason {
    match e {
        StowError::Refused(r) => r.reason,
        StowError::Bad(m) => panic!("bad request: {m}"),
    }
}

/// Every item in a slot, as a walk of the world finds it.
fn walked(w: &World) -> Vec<EntityId> {
    let mut walked: Vec<EntityId> = Vec::new();
    for e in w.entities() {
        if let Some(container) = e.container() {
            walked.extend(container.items());
        }
    }
    walked.sort();
    walked
}

#[test]
fn stock_is_written_only_when_it_is_endless() {
    let shown = |stock| {
        serde_json::to_value(Container {
            stock,
            ..Container::default()
        })
        .unwrap()
    };
    let limited = shown(Stock::Limited);
    assert_eq!(limited, json!({"slots": []}), "{limited}");
    let endless = shown(Stock::Endless);
    assert_eq!(endless["stock"], json!("endless"), "{endless}");
    assert_eq!(endless.as_object().unwrap().len(), 2, "{endless}");
    assert_eq!(Stock::Limited.name(), "limited");
    assert_eq!(Stock::Endless.name(), "endless");
    // What is not one of the two is refused, naming them.
    let e = serde_json::from_value::<Container>(json!({"slots": [], "stock": "infinite"}))
        .unwrap_err()
        .to_string();
    assert!(e.contains("endless") && e.contains("limited"), "{e}");
    // A crate written without `stock` loads and saves byte-equal, and is limited.
    let mut w = World::new("w", 1);
    let plain = holder(&mut w, "Crate", Stock::Limited, vec![Slot::named("in")]);
    let a = add(&mut w, "a", vec![item(1.0, &[])]);
    w.stow(a, plain, "in").unwrap();
    let text = w.to_json().unwrap();
    assert!(!text.contains("stock"), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(back.to_json().unwrap(), text);
    assert_eq!(
        back.entity(plain).unwrap().container().unwrap().stock,
        Stock::Limited
    );
    // With it, the word is in the text and comes back.
    w.entity_mut(plain).unwrap().container_mut().unwrap().stock = Stock::Endless;
    let text = w.to_json().unwrap();
    assert!(text.contains(r#""stock": "endless""#), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(back.to_json().unwrap(), text);
    assert!(back.is_endless_stock(a));
    w.validate().unwrap();
}

#[test]
fn a_take_out_of_endless_stock_copies_the_item_and_what_it_holds_and_the_original_stays() {
    let (mut w, endless, marine) = crate_and_marine();
    let kit = kit_with_pouch(&mut w);
    w.stow(kit, endless, "in").unwrap();
    let (pouch, mag) = {
        let held: Vec<EntityId> = w
            .entity(kit)
            .unwrap()
            .container()
            .unwrap()
            .items()
            .collect();
        let pouch = held[0];
        let mag = w
            .entity(pouch)
            .unwrap()
            .container()
            .unwrap()
            .items()
            .next()
            .unwrap();
        (pouch, mag)
    };
    assert!(w.is_endless_stock(kit));
    assert_eq!(w.stock_copy_size(kit).unwrap(), 3);
    let next = w.next_entity_id();
    let landed = w.move_into(kit, 1, marine, "hands").unwrap();
    assert_eq!(landed.copy_of, Some(kit));
    let copy = landed.item;
    assert_ne!(copy, kit);
    assert_eq!(landed.inside.container, marine);
    // The copy is the next id, then what it holds depth first: the pouch, then its magazine.
    assert_eq!(copy, next);
    assert_eq!(EntityId(next.0 + 2), {
        let pouch_copy = w
            .entity(copy)
            .unwrap()
            .container()
            .unwrap()
            .items()
            .next()
            .unwrap();
        w.entity(pouch_copy)
            .unwrap()
            .container()
            .unwrap()
            .items()
            .next()
            .unwrap()
    });
    // The original is where it was, with what it held.
    let was = w.inside(kit);
    assert_eq!(was.unwrap().container, endless);
    assert_eq!(
        w.entity(kit)
            .unwrap()
            .container()
            .unwrap()
            .items()
            .collect::<Vec<_>>(),
        [pouch]
    );
    assert_eq!(
        w.entity(pouch)
            .unwrap()
            .container()
            .unwrap()
            .items()
            .collect::<Vec<_>>(),
        [mag]
    );
    // The copy's components are the original's, its slots list the copies.
    let (a, b) = (w.entity(kit).unwrap(), w.entity(copy).unwrap());
    assert_eq!(a.name, b.name);
    assert_eq!(a.prefab, b.prefab);
    assert_eq!(a.item(), b.item());
    let pouch_copy = b.container().unwrap().items().next().unwrap();
    assert_ne!(pouch_copy, pouch);
    let (a, b) = (w.entity(pouch).unwrap(), w.entity(pouch_copy).unwrap());
    assert_eq!(a.item(), b.item());
    assert_eq!(a.position, b.position);
    let mag_copy = b.container().unwrap().items().next().unwrap();
    assert_ne!(mag_copy, mag);
    // No copy is a prefab child or belongs to another entity.
    for id in [copy, pouch_copy, mag_copy] {
        let e = w.entity(id).unwrap();
        assert_eq!(e.parent, None, "{id}");
        assert_eq!(e.prefab_child, None, "{id}");
        assert!(w.is_stowed(id));
    }
    assert_eq!(w.stowed_ids(), walked(&w));
    w.validate().unwrap();
    // The crate's mass is what it was: the copy weighs on the marine.
    let mut notes = crate::MassNotes::default();
    let kit_mass = w.carried_mass_kg(kit, &mut notes);
    let mut notes = crate::MassNotes::default();
    assert_eq!(w.carried_mass_kg(copy, &mut notes), kit_mass);
}

#[test]
fn taking_it_out_twice_gives_two_distinct_copies() {
    let (mut w, endless, marine) = crate_and_marine();
    let mag = add(&mut w, "Mag", vec![item(0.1, &["magazine"])]);
    w.stow(mag, endless, "in").unwrap();
    let one = w.move_into(mag, 1, marine, "hands").unwrap();
    let two = w.move_into(mag, 1, marine, "hands").unwrap();
    assert_ne!(one.item, two.item);
    assert_ne!(one.item, mag);
    assert_ne!(two.item, mag);
    assert_eq!((one.copy_of, two.copy_of), (Some(mag), Some(mag)));
    assert_eq!(w.inside(mag).unwrap().container, endless);
    assert_eq!(w.stock_copy_size(mag).unwrap(), 1);
    w.validate().unwrap();
}

#[test]
fn a_limited_container_still_moves_the_item() {
    let (mut w, _, marine) = crate_and_marine();
    let locker = holder(&mut w, "Locker", Stock::Limited, vec![Slot::named("in")]);
    let mag = add(&mut w, "Mag", vec![item(0.1, &["magazine"])]);
    w.stow(mag, locker, "in").unwrap();
    assert!(!w.is_endless_stock(mag));
    assert_eq!(w.stock_copy_size(mag).unwrap(), 1, "counted, never copied");
    let before = w.entity_count();
    let landed = w.move_into(mag, 1, marine, "hands").unwrap();
    assert_eq!(landed.item, mag);
    assert_eq!(landed.copy_of, None);
    assert_eq!(w.inside(mag).unwrap().container, marine);
    assert!(
        w.entity(locker)
            .unwrap()
            .container()
            .unwrap()
            .items()
            .next()
            .is_none()
    );
    assert_eq!(w.entity_count(), before);
    // On the ground too: the item itself.
    let taken = w.take_out(mag, 1).unwrap();
    assert_eq!(taken, Taken::Itself(mag));
    assert!(!taken.is_copy());
    assert_eq!(taken.id(), mag);
    // An item on the ground is nobody's stock.
    let ground = add(&mut w, "Ground", vec![item(1.0, &[])]);
    assert!(!w.is_endless_stock(ground));
    assert_eq!(w.take_out(ground, 1).unwrap(), Taken::Itself(ground));
    w.validate().unwrap();
}

#[test]
fn count_units_out_of_endless_stock_are_copied_and_the_stack_keeps_them_all() {
    let (mut w, endless, marine) = crate_and_marine();
    let rounds = add(
        &mut w,
        "Rounds",
        vec![Component::Item(Item {
            mass_kg: 0.01,
            stack_max: 10,
            count: 10,
            ..Item::default()
        })],
    );
    w.stow(rounds, endless, "in").unwrap();
    let landed = w.move_into(rounds, 3, marine, "hands").unwrap();
    assert_eq!(landed.copy_of, Some(rounds));
    assert_eq!(w.entity(landed.item).unwrap().item().unwrap().count, 3);
    assert_eq!(w.entity(rounds).unwrap().item().unwrap().count, 10);
    assert_eq!(w.inside(rounds).unwrap().container, endless);
    // A count that is no count of the stack is refused, as everywhere.
    for bad in [0, 11] {
        let e = w.move_into(rounds, bad, marine, "hands").unwrap_err();
        assert!(e.to_string().contains("`count` is"), "{e}");
    }
    // A limited stack splits as before: a new entity with the units, the stack gives them up.
    let locker = holder(&mut w, "Locker", Stock::Limited, vec![Slot::named("in")]);
    w.unstow(rounds);
    w.stow(rounds, locker, "in").unwrap();
    let landed = w.move_into(rounds, 4, marine, "hands").unwrap();
    assert_ne!(landed.item, rounds);
    assert_eq!(landed.copy_of, None);
    assert_eq!(w.entity(landed.item).unwrap().item().unwrap().count, 4);
    assert_eq!(w.entity(rounds).unwrap().item().unwrap().count, 6);
    w.validate().unwrap();
}

#[test]
fn a_box_inside_an_endless_crate_is_endless_only_if_it_says_so() {
    let (mut w, endless, marine) = crate_and_marine();
    let box_item = add(
        &mut w,
        "Box",
        vec![
            item(0.5, &["box"]),
            Component::Container(Container {
                slots: vec![Slot::named("in")],
                ..Container::default()
            }),
        ],
    );
    w.stow(box_item, endless, "in").unwrap();
    let mag = add(&mut w, "Mag", vec![item(0.1, &["magazine"])]);
    w.stow(mag, box_item, "in").unwrap();
    // Out of the limited box: the magazine moves.
    assert!(!w.is_endless_stock(mag));
    let landed = w.move_into(mag, 1, marine, "hands").unwrap();
    assert_eq!(landed.item, mag);
    assert_eq!(landed.copy_of, None);
    // The box itself comes out of the endless crate: a copy, with what it holds now.
    assert!(w.is_endless_stock(box_item));
    let landed = w.move_into(box_item, 1, marine, "hands").unwrap();
    assert_eq!(landed.copy_of, Some(box_item));
    assert_eq!(w.stock_copy_size(box_item).unwrap(), 1);
    assert!(
        w.entity(landed.item)
            .unwrap()
            .container()
            .unwrap()
            .items()
            .next()
            .is_none(),
        "the magazine left the box before it was copied"
    );
    w.validate().unwrap();
    // A box that says so is endless itself.
    let endless_box = add(
        &mut w,
        "Endless Box",
        vec![
            item(0.5, &["box"]),
            Component::Container(Container {
                slots: vec![Slot::named("in")],
                stock: Stock::Endless,
                ..Container::default()
            }),
        ],
    );
    w.stow(endless_box, endless, "in").unwrap();
    w.unstow(mag);
    w.stow(mag, endless_box, "in").unwrap();
    assert!(w.is_endless_stock(mag));
    let landed = w.move_into(mag, 1, marine, "hands").unwrap();
    assert_eq!(landed.copy_of, Some(mag));
    assert_eq!(w.inside(mag).unwrap().container, endless_box);
    w.validate().unwrap();
}

#[test]
fn a_copy_over_its_cap_is_refused_naming_the_item_and_changes_nothing() {
    let (mut w, endless, marine) = crate_and_marine();
    let kit = add(
        &mut w,
        "Kit",
        vec![
            item(1.0, &["kit"]),
            Component::Container(Container {
                slots: vec![Slot::named("in")],
                ..Container::default()
            }),
        ],
    );
    w.stow(kit, endless, "in").unwrap();
    // The kit and one less than the cap of items: the cap exactly.
    for _ in 0..STOCK_COPY_MAX_ENTITIES - 1 {
        let one = add(&mut w, "One", vec![item(0.1, &[])]);
        w.stow(one, kit, "in").unwrap();
    }
    assert_eq!(w.stock_copy_size(kit).unwrap(), STOCK_COPY_MAX_ENTITIES);
    let one = add(&mut w, "One", vec![item(0.1, &[])]);
    w.stow(one, kit, "in").unwrap();
    // One more is no size but the refusal, naming the kit.
    let e = w.stock_copy_size(kit).unwrap_err();
    assert_eq!(reason(e.clone()), Reason::TooLarge);
    assert!(e.to_string().contains(&format!("item {kit} (Kit,")), "{e}");
    let (count, next) = (w.entity_count(), w.next_entity_id());
    let e = w.move_into(kit, 1, marine, "hands").unwrap_err();
    assert_eq!(reason(e.clone()), Reason::TooLarge);
    let text = e.to_string();
    assert!(text.starts_with("too_large: item "), "{text}");
    assert!(text.contains(&format!("item {kit} (Kit,")), "{text}");
    assert!(text.contains("256"), "{text}");
    assert_eq!((w.entity_count(), w.next_entity_id()), (count, next));
    assert_eq!(w.inside(kit).unwrap().container, endless);
    // So is a transfer out of it, when it is planned.
    let e = w
        .plan_transfer(
            &TransferRequest {
                who: marine,
                kind: TransferKind::Move,
                item: kit,
                to: Some((marine, "hands")),
                count: None,
                at: None,
                throw: None,
            },
            0,
            1.0 / 60.0,
        )
        .unwrap_err();
    assert_eq!(reason(e), Reason::TooLarge);
    w.validate().unwrap();
}

#[test]
fn a_take_out_onto_the_ground_gives_a_copy_and_the_item_stays_in_its_slot() {
    let (mut w, endless, marine) = crate_and_marine();
    let mag = add(&mut w, "Mag", vec![item(0.1, &["magazine"])]);
    w.stow(mag, endless, "in").unwrap();
    let taken = w.take_out(mag, 1).unwrap();
    assert_eq!(taken, Taken::Copy(taken.id()));
    assert!(taken.is_copy());
    assert_ne!(taken.id(), mag);
    assert!(w.is_stowed(mag));
    assert!(!w.is_stowed(taken.id()));
    // The caller puts it on the ground: out of a slot it never was in, where it is aimed.
    assert!(!w.unstow(taken.id()));
    w.entity_mut(taken.id()).unwrap().position = [2.0, 0.0, 0.0];
    assert_eq!(w.inside(mag).unwrap().container, endless);
    w.validate().unwrap();
    // A drop and a throw out of the crate land a copy too.
    for kind in [TransferKind::Drop, TransferKind::Throw] {
        let mag = add(&mut w, "Mag", vec![item(0.1, &["magazine"])]);
        w.stow(mag, endless, "in").unwrap();
        let request = TransferRequest {
            who: marine,
            kind,
            item: mag,
            to: None,
            count: None,
            at: (kind == TransferKind::Drop).then_some([1.0, 0.0, 0.0]),
            throw: (kind == TransferKind::Throw).then_some(crate::ItemThrow {
                speed_mps: 5.0,
                toward: None,
            }),
        };
        let planned = w.plan_transfer(&request, 0, 1.0 / 60.0).unwrap();
        w.push_transfer(marine, planned.clone()).unwrap();
        let applied = w.apply_transfer(marine, &planned).unwrap();
        assert_eq!(applied.copy_of, Some(mag), "{kind:?}");
        assert_ne!(applied.item, mag);
        assert!(applied.to.is_none());
        // A drop lands where it was aimed, a throw at the character's feet for now.
        let expected = if kind == TransferKind::Drop {
            [1.0, 0.0, 0.0]
        } else {
            [0.5, 0.0, 0.0]
        };
        assert_eq!(applied.position, Some(expected), "{kind:?}");
        assert!(w.is_stowed(mag));
        assert!(!w.is_stowed(applied.item));
        w.pop_transfer(marine);
        w.validate().unwrap();
    }
}

#[test]
fn a_transfer_out_of_endless_stock_lands_a_copy() {
    let (mut w, endless, marine) = crate_and_marine();
    let kit = kit_with_pouch(&mut w);
    w.stow(kit, endless, "in").unwrap();
    let request = TransferRequest {
        who: marine,
        kind: TransferKind::Move,
        item: kit,
        to: Some((marine, "hands")),
        count: None,
        at: None,
        throw: None,
    };
    let planned = w.plan_transfer(&request, 0, 1.0 / 60.0).unwrap();
    w.push_transfer(marine, planned.clone()).unwrap();
    // Meanwhile the item is the one under way, as for any move.
    assert!(w.is_moving(kit));
    let applied = w.apply_transfer(marine, &planned).unwrap();
    assert_eq!(applied.copy_of, Some(kit));
    assert_ne!(applied.item, kit);
    assert_eq!(applied.from, w.inside(kit));
    assert_eq!(applied.to.unwrap().container, marine);
    assert!(w.is_stowed(kit));
    // The copy is a thing of its own now: nothing takes it out of endless stock any more.
    assert!(!w.is_endless_stock(applied.item));
    w.validate().unwrap();
}

#[test]
fn an_item_removed_under_a_transfer_lands_nothing_and_copies_nothing() {
    let (mut w, endless, marine) = crate_and_marine();
    let kit = kit_with_pouch(&mut w);
    w.stow(kit, endless, "in").unwrap();
    let request = TransferRequest {
        who: marine,
        kind: TransferKind::Move,
        item: kit,
        to: Some((marine, "hands")),
        count: None,
        at: None,
        throw: None,
    };
    let planned = w.plan_transfer(&request, 0, 1.0 / 60.0).unwrap();
    w.push_transfer(marine, planned.clone()).unwrap();
    w.remove_entity(kit);
    let count = w.entity_count();
    let e = w.apply_transfer(marine, &planned).unwrap_err();
    assert_eq!(reason(e.clone()), Reason::Missing);
    assert!(e.to_string().contains(&format!("item {kit}")), "{e}");
    assert_eq!(w.entity_count(), count, "no stray copy");
    w.pop_transfer(marine);
    w.validate().unwrap();
}

#[test]
fn a_full_target_refuses_and_copies_nothing() {
    let (mut w, endless, _) = crate_and_marine();
    let full = holder(
        &mut w,
        "Full",
        Stock::Limited,
        vec![Slot {
            max_count: Some(1),
            ..Slot::named("in")
        }],
    );
    let one = add(&mut w, "One", vec![item(0.1, &[])]);
    w.stow(one, full, "in").unwrap();
    let mag = add(&mut w, "Mag", vec![item(0.1, &["magazine"])]);
    w.stow(mag, endless, "in").unwrap();
    let count = w.entity_count();
    let e = w.move_into(mag, 1, full, "in").unwrap_err();
    assert_eq!(reason(e.clone()), Reason::FullCount);
    assert_eq!(w.entity_count(), count, "no copy was made");
    assert_eq!(w.inside(mag).unwrap().container, endless);
    // A slot that would not have the item has no copy of it either.
    let picky = holder(
        &mut w,
        "Picky",
        Stock::Limited,
        vec![Slot {
            accepts: crate::AcceptRule {
                all: vec!["no.such.tag".to_owned()],
                ..crate::AcceptRule::default()
            },
            ..Slot::named("in")
        }],
    );
    let with_picky = w.entity_count();
    let e = w.move_into(mag, 1, picky, "in").unwrap_err();
    assert_eq!(reason(e), Reason::NotAccepted);
    assert_eq!(w.entity_count(), with_picky, "no copy was made");
    w.validate().unwrap();
}

#[test]
fn an_endless_container_inside_itself_is_refused_and_cannot_be_put_in_itself() {
    let (mut w, endless, _) = crate_and_marine();
    // A document that lists the endless crate in its own slot is refused when it is read.
    let text = w.to_json().unwrap();
    let mut doc: serde_json::Value = serde_json::from_str(&text).unwrap();
    let first = &doc["entities"][0]["components"][0];
    assert_eq!(first["slots"][0]["name"], json!("in"), "{doc}");
    assert_eq!(first["stock"], json!("endless"), "{doc}");
    let slots = &mut doc["entities"][0]["components"][0]["slots"];
    slots[0]["items"] = json!([endless.0]);
    // Its chain of containers loops: refused, as a document is.
    let e = World::from_json(&doc.to_string()).unwrap_err().to_string();
    assert!(e.contains("loop") || e.contains("inside itself"), "{e}");
    // A crate that is an item too and says so, inside the endless one: into one of its own
    // slots is the rule of the cycle, as for any container, copy or no copy.
    let own = endless_item(&mut w, "Box Crate", &["crate"]);
    w.stow(own, endless, "in").unwrap();
    let e = w.move_into(own, 1, own, "in").unwrap_err();
    assert_eq!(reason(e), Reason::Cycle);
    // A second endless box in the crate, and the crate into the box: a loop, refused too.
    let other = endless_item(&mut w, "Other Box", &["box"]);
    w.stow(other, own, "in").unwrap();
    w.validate().unwrap();
    let e = w.move_into(own, 1, other, "in").unwrap_err();
    assert_eq!(reason(e), Reason::Cycle);
    w.validate().unwrap();
}

#[test]
fn what_belongs_to_the_item_is_copied_with_it() {
    let (mut w, endless, marine) = crate_and_marine();
    // A kit prefab with a lid: the instance is an item with a slot, the lid its child.
    let prefab: Prefab = serde_json::from_value(json!({
        "id": "kit", "name": "Kit",
        "components": [
            {"type": "item", "mass_kg": 1.0, "tags": ["kit"]},
            {"type": "container", "slots": [{"name": "in"}]}
        ],
        "children": [{"name": "Lid", "offset": [0.0, 0.1, 0.0]}]
    }))
    .unwrap();
    w.put_prefab(prefab).unwrap();
    let kit = w.spawn_prefab("kit", Spawn::default()).unwrap().id;
    let lid = w.children(kit)[0];
    assert_eq!(w.entity(lid).unwrap().parent, Some(kit));
    w.stow(kit, endless, "in").unwrap();
    let mag = add(&mut w, "Mag", vec![item(0.1, &["magazine"])]);
    w.stow(mag, kit, "in").unwrap();
    // The kit, its lid, then the magazine: three.
    assert_eq!(w.stock_copy_size(kit).unwrap(), 3);
    let next = w.next_entity_id();
    let landed = w.move_into(kit, 1, marine, "hands").unwrap();
    let copy = landed.item;
    assert_eq!(copy, next);
    let lid_copy = w.children(copy)[0];
    assert_eq!(
        lid_copy,
        EntityId(next.0 + 1),
        "the child comes right after it"
    );
    assert_ne!(lid_copy, lid);
    assert_eq!(w.entity(lid_copy).unwrap().parent, Some(copy));
    assert_eq!(w.entity(lid_copy).unwrap().prefab_child, Some(0));
    assert_eq!(w.entity(lid_copy).unwrap().prefab, None);
    assert_eq!(w.entity(copy).unwrap().prefab.as_deref(), Some("kit"));
    assert_eq!(
        w.entity(copy)
            .unwrap()
            .container()
            .unwrap()
            .items()
            .next()
            .unwrap(),
        EntityId(next.0 + 2)
    );
    // The original's lid is still the original's.
    assert_eq!(w.entity(lid).unwrap().parent, Some(kit));
    assert_eq!(w.children(kit), [lid]);
    assert_eq!(w.next_entity_id(), EntityId(next.0 + 3));
    w.validate().unwrap();
    // What was copied is written and read back as it is.
    let text = w.to_json().unwrap();
    let back = World::from_json(&text).unwrap();
    assert_eq!(back.to_json().unwrap(), text);
    assert_eq!(back.children(copy), [lid_copy]);
    assert_eq!(back.entity(lid_copy).unwrap().parent, Some(copy));
    // Removing the copy takes its lid with it, as removing the kit takes its.
    w.remove_entity(copy);
    assert!(w.entity(lid_copy).is_none());
    assert!(w.entity(lid).is_some());
    w.validate().unwrap();
}
