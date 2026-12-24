//! The document's text in pieces: the same text, kept up to date for what a change touched.

use super::instance::{child, compound, house, lots};
use crate::text::Text;
use crate::{
    Changes, Character, Component, Entity, EntityDraft, EntityId, Objective, Prefab, Shape,
    ShapeKind, Spawn, VarValue, World,
};
use std::borrow::Cow;

/// `after` is `before` changed by something that can be listed: the text follows it and is
/// what making it again gives, byte for byte; `written` is how many pieces that took.
fn follows(text: &mut Text, before: &World, after: &World, what: &str, written: usize) {
    let changes: Changes = after
        .changes_since(before)
        .unwrap_or_else(|| panic!("{what}: the change cannot be listed"));
    text.update(before, after, &changes, &as_is)
        .unwrap_or_else(|e| panic!("{what}: {e}"));
    let again = after.text().unwrap();
    assert_eq!(
        text.as_str(),
        again.as_str(),
        "{what}: the text that followed is not the text made again"
    );
    assert_eq!(
        text.as_str(),
        after.to_json_unchecked().unwrap(),
        "{what}: not the document's text"
    );
    assert_eq!(text.pieces(), again.pieces(), "{what}: pieces");
    assert_eq!(text.written(), written, "{what}: pieces written");
}

/// The entities as the world holds them.
fn as_is(e: &Entity) -> Cow<'_, Entity> {
    Cow::Borrowed(e)
}

/// The entities as a simulation hashes them: every character at the origin.
fn at_rest(e: &Entity) -> Cow<'_, Entity> {
    if e.character().is_none() {
        return Cow::Borrowed(e);
    }
    let mut still = e.clone();
    still.position = [0.0; 3];
    still.rotation_y_deg = 0.0;
    Cow::Owned(still)
}

fn plain(name: &str, at: [f64; 3]) -> EntityDraft {
    EntityDraft {
        name: name.into(),
        position: at,
        components: vec![Component::Shape(Shape {
            visible: true,
            kind: ShapeKind::Box,
            size: [1.0, 2.0, 3.0],
            color: [0.5; 3],
            solid: true,
            ..crate::Shape::default()
        })],
        ..EntityDraft::default()
    }
}

/// A world with what the text has to tell apart, and the ids it hands out: five lots (an
/// instance and six children each: ids 1 to 35), a compound whose first child places a house
/// with a door (36 to 40), two plain entities, the second below the first (41, 42), and a
/// character (43).
fn mixed() -> World {
    let mut world = lots(5);
    world.put_prefab(house()).unwrap();
    world.put_prefab(compound()).unwrap();
    let spawned = world.spawn_prefab("compound", Spawn::default()).unwrap();
    assert_eq!((spawned.id, spawned.children.len()), (EntityId(36), 3));
    let a = world.add_entity(plain("a", [1.0, 0.0, 2.0])).unwrap();
    let b = world
        .add_entity(EntityDraft {
            name: "quote \" and\nnewline \u{1F600}".into(),
            position: [-1e-7, 0.1 + 0.2, 999_999.999_999_9],
            rotation_y_deg: -0.0,
            ..EntityDraft::default()
        })
        .unwrap();
    world.entity_mut(b).unwrap().parent = Some(a);
    let runner = world
        .add_entity(EntityDraft {
            name: "Runner".into(),
            position: [3.0, 0.0, 3.0],
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    assert_eq!((a, b, runner), (EntityId(41), EntityId(42), EntityId(43)));
    world
}

#[test]
fn the_text_in_pieces_is_the_document_text() {
    let empty = World::new("", 0);
    assert_eq!(
        empty.text().unwrap().as_str(),
        empty.to_json_unchecked().unwrap()
    );
    assert_eq!(empty.text().unwrap().pieces(), 0);
    for world in [
        super::example_world(),
        super::full_world(),
        lots(40),
        mixed(),
        World::from_json(super::EXAMPLE_COMPACT).unwrap(),
    ] {
        world.validate().unwrap();
        let text = world.text().unwrap();
        assert_eq!(text.as_str(), world.to_json_unchecked().unwrap());
        assert_eq!(text.len(), text.as_str().len());
        assert!(!text.is_empty());
        // The same cut, with the characters at rest: as many pieces, all written once.
        let rest = Text::of(&world, &at_rest).unwrap();
        assert_eq!(rest.pieces(), text.pieces());
        assert_eq!(rest.written(), text.pieces());
    }
}

#[test]
fn an_updated_text_is_the_text_made_again() {
    let mut world = mixed();
    let mut text = Text::of(&world, &as_is).unwrap();
    assert_eq!(text.as_str(), &world.to_json_unchecked().unwrap());

    // A rename: one piece.
    let mut next = world.clone();
    next.entity_mut(EntityId(41)).unwrap().name = "renamed".into();
    follows(&mut text, &world, &next, "a rename", 1);
    world = next;

    // An entity more (44), then one below it (45): themselves, and the one they belong to.
    let mut next = world.clone();
    let added = next.add_entity(plain("added", [0.0; 3])).unwrap();
    follows(&mut text, &world, &next, "an entity added", 1);
    world = next;
    assert_eq!(added, EntityId(44));
    let mut next = world.clone();
    let below = next.add_entity(EntityDraft::default()).unwrap();
    next.entity_mut(below).unwrap().parent = Some(added);
    follows(&mut text, &world, &next, "an entity below another", 2);
    world = next;
    assert_eq!(below, EntityId(45));

    // An instance (46) with its children (47 to 52): its piece holds them all.
    let mut next = world.clone();
    let gate = next
        .spawn_prefab(
            "lot",
            Spawn {
                position: [40.0, 0.0, 40.0],
                ..Spawn::default()
            },
        )
        .unwrap()
        .id;
    follows(&mut text, &world, &next, "an instance", 1);
    world = next;
    assert_eq!(gate, EntityId(46));
    let house = EntityId(47);
    assert_eq!(world.entity(house).unwrap().prefab_child, Some(0));

    // Moved: its children move with it, and stay inside its piece.
    let mut next = world.clone();
    next.place_entity(gate, [41.0, 0.0, 41.0], 10.0).unwrap();
    follows(&mut text, &world, &next, "an instance moved", 1);
    world = next;

    // A child edited: the difference is written on the instance.
    let mut next = world.clone();
    next.entity_mut(house).unwrap().position[1] = 2.5;
    follows(&mut text, &world, &next, "a child edited", 1);
    world = next;

    // An entity of its own under the instance, then told to be the prefab's child: it has
    // the higher id, so the child that was there keeps its place.
    let mut next = world.clone();
    let own = next
        .add_entity(EntityDraft {
            name: "shed".into(),
            ..EntityDraft::default()
        })
        .unwrap();
    next.entity_mut(own).unwrap().parent = Some(gate);
    follows(&mut text, &world, &next, "an entity under an instance", 2);
    world = next;
    assert_eq!(own, EntityId(53));
    let mut next = world.clone();
    next.entity_mut(own).unwrap().prefab_child = Some(0);
    follows(&mut text, &world, &next, "told to be a prefab child", 2);
    world = next;

    // The child that was there removed (under the map's feet, to name the removed ones):
    // the one told to be the prefab's child takes its place and goes inside the instance's
    // piece, which says so.
    let mut next = world.clone();
    next.entities.remove(house);
    let changes = next.changes_since(&world).unwrap();
    assert_eq!(changes.removed, vec![house]);
    text.update(&world, &next, &changes, &as_is).unwrap();
    assert_eq!(text.as_str(), next.text().unwrap().as_str());
    assert_eq!(text.written(), 1);
    world = next;

    // Deeper: a child of the first lot scaled (the instance's piece), and the door of the
    // house inside the compound renamed (the compound's piece, two levels up).
    let mut next = world.clone();
    next.set_scale(EntityId(7), crate::Scale::uniform(2.0))
        .unwrap();
    follows(&mut text, &world, &next, "a child of an instance scaled", 1);
    world = next;
    let mut next = world.clone();
    next.entity_mut(EntityId(38)).unwrap().name = "back door".into();
    follows(
        &mut text,
        &world,
        &next,
        "a door inside an instance inside an instance",
        1,
    );
    world = next;

    // What is not an entity.
    let mut next = world.clone();
    next.name = "Renamed \"world\"".into();
    next.seed = u64::MAX;
    follows(&mut text, &world, &next, "the world renamed", 0);
    world = next;
    let mut next = world.clone();
    next.vars
        .insert("score".into(), VarValue::Number(1.0 / 3.0));
    next.objectives.push(Objective {
        id: "win".into(),
        title: "Hold the \u{201C}gate\u{201D}".into(),
        status: Default::default(),
        hidden: false,
    });
    follows(&mut text, &world, &next, "the scenario", 0);
    world = next;

    // A removal with what belongs to it, then an instance with everything below it.
    let mut next = world.clone();
    next.remove_entity(EntityId(41)).unwrap();
    let changes = next.changes_since(&world).unwrap();
    assert_eq!(changes.removed, vec![EntityId(41), EntityId(42)]);
    follows(
        &mut text,
        &world,
        &next,
        "an entity with one below it removed",
        0,
    );
    world = next;
    let mut next = world.clone();
    next.remove_entity(gate).unwrap();
    let changes = next.changes_since(&world).unwrap();
    assert_eq!(changes.removed, [46, 48, 49, 50, 51, 52, 53].map(EntityId));
    follows(&mut text, &world, &next, "an instance removed", 0);
    world = next;

    // Through a simulation's eyes: a character at the origin wherever it stands, and a
    // child of an instance that became one: the instance writes where it stands, seen from
    // the origin.
    let mut rest = Text::of(&world, &at_rest).unwrap();
    let seen = |w: &World| Text::of(w, &at_rest).unwrap().as_str().to_owned();
    assert_eq!(rest.as_str(), seen(&world));
    let mut next = world.clone();
    next.entity_mut(EntityId(43)).unwrap().position[0] = 12.5;
    let changes = next.changes_since(&world).unwrap();
    rest.update(&world, &next, &changes, &at_rest).unwrap();
    assert_eq!(rest.as_str(), seen(&next));
    assert_eq!(rest.written(), 1);
    world = next;
    let mut next = world.clone();
    next.entity_mut(EntityId(2))
        .unwrap()
        .set_component(Component::Character(Character::default()));
    let changes = next.changes_since(&world).unwrap();
    rest.update(&world, &next, &changes, &at_rest).unwrap();
    assert_eq!(rest.as_str(), seen(&next));
    // The instance's piece says the child stands at the origin, not where it was placed.
    assert!(
        rest.as_str().contains(
            "\"index\": 0,\n          \"position\": [\n            0.0,\n            0.0,\n            0.0\n          ]"
        ),
        "the child's edit does not rest it"
    );
}

#[test]
fn what_cannot_be_listed_is_left_to_making_the_text_again() {
    let world = mixed();
    let mut next = world.clone();
    next.entity_mut(EntityId(41)).unwrap().parent = Some(EntityId(1));
    assert!(next.changes_since(&world).is_none(), "reparented");
    let mut next = world.clone();
    next.prefabs.clear();
    assert!(next.changes_since(&world).is_none(), "the prefabs");
    let mut next = world.clone();
    next.put_prefab(Prefab {
        id: "another".into(),
        name: "Another".into(),
        components: Vec::new(),
        children: vec![child("c", [0.0; 3], [1.0; 3])],
    })
    .unwrap();
    assert!(next.changes_since(&world).is_none(), "a prefab more");
    let mut next = world.clone();
    next.next_entity_id = EntityId(10);
    assert!(next.changes_since(&world).is_none(), "the counter lowered");
}

#[test]
fn an_update_writes_the_pieces_of_what_changed_however_large_the_world() {
    // 200 lots (1 to 1400) and 2 000 plain entities (1401 to 3400): 2 200 pieces.
    let mut world = lots(200);
    for i in 0..2_000 {
        world
            .add_entity(plain(
                &format!("block-{i}"),
                [i as f64, 0.0, 500.0 + (i % 7) as f64],
            ))
            .unwrap();
    }
    let mut text = Text::of(&world, &as_is).unwrap();
    assert_eq!(text.written(), text.pieces());
    assert_eq!(text.pieces(), 2_200);
    let mut next = world.clone();
    next.entity_mut(EntityId(2_100)).unwrap().name = "moved".into();
    follows(&mut text, &world, &next, "one entity of 3 400", 1);
    world = next;
    let mut next = world.clone();
    for i in 0..10 {
        next.entity_mut(EntityId(1_500 + i)).unwrap().position[1] = 1.0;
    }
    follows(&mut text, &world, &next, "ten entities", 10);
    world = next;
    // The gate of the last lot (1394 to 1400): its instance's piece, and no other.
    let mut next = world.clone();
    next.entity_mut(EntityId(1_400)).unwrap().rotation_y_deg = 5.0;
    follows(&mut text, &world, &next, "a child of the last instance", 1);
}

#[test]
fn the_text_is_cut_where_the_format_writes_its_lines() {
    let world = super::example_world();
    let text = world.text().unwrap();
    let full = text.as_str();
    assert!(full.starts_with("{\n  \"gamecraft\": 1,\n  \"name\": \"Valley\","));
    assert!(full.contains("  \"entities\": [\n    {\n      \"id\": 1,"));
    assert!(full.ends_with("    }\n  ]\n}"));
    assert_eq!(text.pieces(), 2);
    // The children of an instance are inside its piece.
    assert_eq!(lots(3).text().unwrap().pieces(), 3);
    assert_eq!(mixed().text().unwrap().pieces(), 5 + 1 + 3);
}

#[test]
fn a_removal_through_the_map_names_what_is_gone() {
    let world = mixed();
    let mut text = Text::of(&world, &as_is).unwrap();
    let mut next = world.clone();
    next.entities.remove(EntityId(1));
    let changes = next.changes_since(&world).unwrap();
    assert_eq!(
        changes.removed,
        vec![EntityId(1)],
        "only the instance: the map was changed under its children's feet"
    );
    assert!(changes.changed.is_empty());
    text.update(&world, &next, &changes, &as_is).unwrap();
    assert_eq!(text.as_str(), next.text().unwrap().as_str());
    // Its children stand on their own now, under a parent that is gone (the writer does not
    // check): six pieces written.
    assert_eq!(text.written(), 6);
}

/// The text a simulation takes its static hash of leaves the wetness of the ground out, as
/// it is made and as it is brought up to date: a world that says it and one that says
/// nothing of it are the same text, and everything else is as the whole text writes it.
#[test]
fn the_text_of_the_static_hash_leaves_the_wetness_of_the_ground_out() {
    let mut world = mixed();
    world.environment.rain = 0.8;
    world.environment.wetness = Some(0.3);
    world.environment.drying_rate_per_s = Some(0.02);
    let whole = Text::of(&world, &at_rest).unwrap();
    assert!(whole.as_str().contains("\"wetness\": 0.3"));
    let mut hashed = Text::of_without_wetness(&world, &at_rest).unwrap();
    assert!(
        !hashed.as_str().contains("\"wetness\""),
        "{}",
        hashed.as_str()
    );
    // Everything else is written: the rain, and the rate.
    assert!(hashed.as_str().contains("\"rain\": 0.8"));
    assert!(hashed.as_str().contains("\"drying_rate_per_s\": 0.02"));
    // The same text as that of a world that says nothing of the wetness.
    let mut plain = world.clone();
    plain.environment.wetness = None;
    assert_eq!(
        hashed.as_str(),
        Text::of_without_wetness(&plain, &at_rest).unwrap().as_str()
    );
    // Brought up to date for a world the ticks dried and a command renamed in: the piece
    // again, and the frame again, still without the wetness.
    let mut next = world.clone();
    next.environment.wetness = Some(0.1);
    next.entity_mut(EntityId(41)).unwrap().name = "renamed".into();
    let changes = next
        .changes_since(&world)
        .expect("a rename and a wetness are a listed change");
    hashed
        .update(&world, &next, &changes, &at_rest)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        hashed.as_str(),
        Text::of_without_wetness(&next, &at_rest).unwrap().as_str()
    );
    assert!(!hashed.as_str().contains("\"wetness\""));
    assert!(hashed.as_str().contains("\"name\": \"renamed\""));
    // The whole text of the same world says it.
    assert!(
        next.to_json_unchecked()
            .unwrap()
            .contains("\"wetness\": 0.1")
    );
}

/// What is not an entity is written for what changed of it. A variable writes what comes
/// after the entities and none of the prefabs; the name of the world, and an entity added
/// (the next id is written before the entities), write what comes before the entities
/// without the prefabs. Each of them wrote all of it, the prefabs of every pack with every
/// variable set. (A change to a prefab cannot be listed, and makes the text again.)
#[test]
fn what_is_not_an_entity_is_written_for_what_changed_of_it() {
    let mut before = mixed();
    for i in 0..60 {
        let mut prefab = house();
        prefab.id = format!("house-{i}");
        before.put_prefab(prefab).unwrap();
    }
    let prefabs = serde_json::to_string_pretty(&before.prefabs.to_vec())
        .unwrap()
        .len();
    assert!(prefabs > 20_000, "{prefabs} bytes of prefabs");
    let mut text = before.text().unwrap();
    let step = |text: &mut Text, before: &World, after: &World, what: &str| {
        let changes = after.changes_since(before).unwrap();
        let was = crate::text_bytes_written();
        text.update(before, after, &changes, &as_is).unwrap();
        let written = crate::text_bytes_written() - was;
        assert_eq!(
            text.as_str(),
            after.to_json_unchecked().unwrap(),
            "{what}: not the document's text"
        );
        assert_eq!(text.len(), text.as_str().len(), "{what}: the length");
        written as usize
    };

    let mut after = before.clone();
    after.vars.insert("alarm".into(), VarValue::Bool(true));
    let written = step(&mut text, &before, &after, "a variable");
    assert!(written < 1_000, "a variable wrote {written} bytes");
    let before = after;

    let mut after = before.clone();
    after.name = "another town".into();
    let written = step(&mut text, &before, &after, "the name");
    assert!(written < 1_000, "the name wrote {written} bytes");
    let before = after;

    let mut after = before.clone();
    after.add_entity(plain("late", [9.0, 0.0, 9.0])).unwrap();
    let written = step(&mut text, &before, &after, "an entity added");
    assert!(written < 2_000, "an entity added wrote {written} bytes");
}
