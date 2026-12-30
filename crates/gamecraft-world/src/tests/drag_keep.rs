//! A drag kept in the document (`docs/design/physics.md`, *Dragging a body*, since
//! 2026-12-29): the `drag` block of a character and the `dragging` it keeps. The block is
//! written only when it says something and reads back; `dragging` names a character of the
//! world, not the one that drags, and a body is dragged by one character; and a change that
//! takes the body from a dragging character is refused where one that leaves it is not.

use crate::{Character, Component, EntityDraft, EntityId, Shape, World};

fn shape() -> Component {
    Component::Shape(Shape::default())
}

/// A world with a crate and three characters: a medic, the body it drags and a walker. The
/// ids of the three.
fn world() -> (World, EntityId, EntityId, EntityId) {
    let mut w = World::new("w", 1);
    w.add_entity(EntityDraft {
        name: "Crate".into(),
        position: [9.0, 0.0, 0.0],
        components: vec![shape()],
        ..EntityDraft::default()
    })
    .unwrap();
    let person = |w: &mut World, name: &str, at: [f64; 3]| {
        w.add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap()
    };
    let medic = person(&mut w, "Medic", [0.0, 0.0, 0.0]);
    let body = person(&mut w, "Body", [0.0, 0.0, 1.0]);
    let walker = person(&mut w, "Walker", [5.0, 0.0, 5.0]);
    (w, medic, body, walker)
}

/// Makes `who` drag `body` in the document, as a kept run writes it.
fn drag(w: &mut World, who: EntityId, body: EntityId) {
    w.entity_mut(who).unwrap().character_mut().unwrap().dragging = Some(body);
}

/// The refusal of `w`, as a whole document is checked; empty when it is accepted.
fn refused(w: &World) -> String {
    w.validate()
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default()
}

fn refused_change(before: &World, w: &World) -> String {
    w.validate_change(before)
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default()
}

/// A text without its whitespace: the document's form whatever its indentation.
fn squeezed(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace()).collect()
}

#[test]
fn a_kept_drag_is_written_only_when_given_and_reads_back() {
    let plain = Character::default();
    let text = serde_json::to_string(&plain).unwrap();
    assert!(
        !text.contains("dragging") && !text.contains("\"drag\""),
        "{text}"
    );
    assert_eq!(serde_json::from_str::<Character>(&text).unwrap(), plain);
    assert_eq!(plain.dragging, None);
    assert_eq!(plain.drag, None);
    // The block with its numbers, and the bare block.
    let with = serde_json::from_str::<Character>(r#"{"drag": {"speed_share": 0.3, "slack_m": 2}}"#)
        .unwrap();
    assert_eq!(with.drag.as_ref().map(|d| d.speed_share()), Some(0.3));
    assert_eq!(with.drag.as_ref().map(|d| d.slack_m()), Some(2.0));
    let bare = serde_json::from_str::<Character>(r#"{"drag": {}}"#).unwrap();
    assert!(bare.drag.is_some(), "the block without numbers is a block");
    // In a document: the holder's component says the body, and the document round-trips
    // through its text with it.
    let (mut w, medic, body, walker) = world();
    drag(&mut w, medic, body);
    w.entity_mut(medic).unwrap().character_mut().unwrap().drag = Some(crate::Drag::new(0.4, 1.0));
    w.validate().unwrap();
    let text = w.to_json().unwrap();
    let compact = squeezed(&text);
    assert!(
        compact.contains(r#""drag":{"speed_share":0.4,"slack_m":1.0}"#)
            && compact.contains(r#""dragging":3"#),
        "{text}"
    );
    assert_eq!(
        text.matches("\"dragging\"").count(),
        1,
        "the walker's says none"
    );
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w, "to the bit");
    assert_eq!(
        back.entity(medic)
            .and_then(|e| e.character())
            .and_then(|c| c.dragging),
        Some(body)
    );
    assert_eq!(
        back.entity(walker)
            .and_then(|e| e.character())
            .and_then(|c| c.dragging),
        None
    );
}

#[test]
fn a_drag_that_names_no_character_or_itself_is_refused_by_name() {
    let (mut w, medic, body, _) = world();
    // No entity of that id.
    drag(&mut w, medic, EntityId(99));
    let why = refused(&w);
    assert!(
        why.contains("character.dragging is 99")
            && why.contains("no entity of this world has that id")
            && why.contains("`dragging`"),
        "{why}"
    );
    // Itself: a character drags another one.
    drag(&mut w, medic, medic);
    let why = refused(&w);
    assert!(
        why.contains("character.dragging is 2") && why.contains("drags another one"),
        "{why}"
    );
    // An entity that is no character.
    drag(&mut w, medic, EntityId(1));
    let why = refused(&w);
    assert!(
        why.contains("character.dragging is entity 1") && why.contains("no `character` component"),
        "{why}"
    );
    // Another character: accepted, up or down as the document has it.
    drag(&mut w, medic, body);
    w.validate().unwrap();
}

#[test]
fn two_characters_dragging_one_body_are_refused_naming_the_field_and_the_other() {
    let (mut w, medic, body, walker) = world();
    drag(&mut w, medic, body);
    drag(&mut w, walker, body);
    let why = refused(&w);
    // Said of the first holder in id order (the medic), naming the other.
    assert!(
        why.starts_with("entity 2: ")
            && why.contains("character.dragging is 3")
            && why.contains("entity 4 drags entity 3 already")
            && why.contains("one character"),
        "{why}"
    );
    // One of them: accepted.
    w.entity_mut(walker)
        .unwrap()
        .character_mut()
        .unwrap()
        .dragging = None;
    w.validate().unwrap();
}

#[test]
fn a_change_that_takes_the_body_from_a_dragging_character_is_refused() {
    let (mut w, medic, body, walker) = world();
    drag(&mut w, medic, body);
    w.validate().unwrap();
    // The body removed: the character that drags it is checked again.
    let mut gone = w.clone();
    gone.remove_entity(body);
    let why = refused_change(&w, &gone);
    assert!(
        why.contains("character.dragging is 3")
            && why.contains("no entity of this world has that id"),
        "{why}"
    );
    // Its `character` component removed: no body, though the entity stays.
    let mut bare = w.clone();
    bare.entity_mut(body).unwrap().remove_component("character");
    let why = refused_change(&w, &bare);
    assert!(
        why.contains("character.dragging is entity 3") && why.contains("no `character` component"),
        "{why}"
    );
    // A change that leaves the body a character is not refused: the walker moves, a crate
    // comes, and the two of the drag are touched.
    let mut other = w.clone();
    other.entity_mut(walker).unwrap().position[0] = 6.0;
    other
        .add_entity(EntityDraft {
            name: "Box".into(),
            position: [3.0, 0.0, 9.0],
            components: vec![shape()],
            ..EntityDraft::default()
        })
        .unwrap();
    assert!(
        refused_change(&w, &other).is_empty(),
        "{}",
        refused_change(&w, &other)
    );
    let mut touched = other.clone();
    touched.entity_mut(body).unwrap().position[2] = 1.5;
    touched.entity_mut(medic).unwrap().position[1] = 0.0;
    assert!(
        refused_change(&other, &touched).is_empty(),
        "{}",
        refused_change(&other, &touched)
    );
    // The holder that goes ends its drag: nothing is refused.
    let mut left = other.clone();
    left.remove_entity(medic);
    left.validate_change(&other).unwrap();
}
