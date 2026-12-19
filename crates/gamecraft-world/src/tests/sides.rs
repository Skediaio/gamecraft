//! The sides of a world (`sides` in the document): a relation per pair of sides and a default
//! for the rest; a world without the section stands as every world did (two sides are enemies,
//! a side is its own friend); the file writes only what is set and reads a pair in either
//! order, once; the checks name the field; an entity's side.

use crate::limits::{MAX_NAME_CHARS, MAX_SIDES};
use crate::{Behaviour, Component, EntityDraft, Relation, Sides, Tags, World};
use serde_json::json;
use std::collections::BTreeSet;

/// A world read from a document that says only this of its sides.
fn with_sides(sides: &str) -> Result<World, crate::WorldError> {
    World::from_json(&format!(
        r#"{{"gamecraft": 1, "name": "w", "seed": 1, "sides": {sides}}}"#
    ))
}

/// A character `name` with a behaviour of `team` and `tags`.
fn of(name: &str, team: &str, tags: &[&str]) -> EntityDraft {
    EntityDraft {
        name: name.into(),
        components: vec![
            Component::Character(crate::Character::default()),
            Component::Behaviour(Behaviour {
                team: team.into(),
                ..Behaviour::default()
            }),
            Component::Tags(Tags {
                tags: tags.iter().map(|t| t.to_string()).collect(),
            }),
        ],
        ..EntityDraft::default()
    }
}

#[test]
fn a_relation_is_named_and_read_by_its_name() {
    assert_eq!(Relation::NAMES, ["friend", "neutral", "enemy"]);
    for name in Relation::NAMES {
        assert_eq!(Relation::of(name).map(Relation::name), Some(name));
    }
    assert_eq!(Relation::of("foe"), None);
    assert_eq!(Relation::of(""), None);
    assert_eq!(
        Relation::of("Enemy"),
        None,
        "as the file spells it, in lower case"
    );
}

#[test]
fn a_world_without_sides_stands_as_every_world_did() {
    let world = World::new("w", 1);
    assert!(world.sides.is_empty());
    assert_eq!(world.sides.default, Relation::Enemy);
    // Two sides are enemies; a side is its own friend.
    assert_eq!(world.relation("blue", "red"), Relation::Enemy);
    assert_eq!(
        world.relation("red", "blue"),
        Relation::Enemy,
        "the same either way"
    );
    assert_eq!(world.relation("blue", "blue"), Relation::Friend);
    assert_eq!(world.sides.pair("blue", "red"), None);
    // The file writes no `sides`: the text is the one it always wrote.
    let text = world.to_json().unwrap();
    assert!(!text.contains("sides"), "{text}");
    // A document without the section reads as the default: an older file loads as it did.
    let back = World::from_json(&text).unwrap();
    assert_eq!(back.sides, Sides::default());
    assert!(back.sides.named().next().is_none());
    assert!(back.sides.sides().is_empty());
}

#[test]
fn the_file_writes_only_what_is_set_and_reads_it_back() {
    let mut world = World::new("w", 1);
    world.sides.set("blue", "red", Relation::Friend);
    assert_eq!(world.sides.pair("blue", "red"), Some(Relation::Friend));
    assert_eq!(world.sides.pair("red", "blue"), Some(Relation::Friend));
    let text = world.to_json().unwrap();
    assert!(text.contains("\"sides\": {"), "{text}");
    assert_eq!(
        serde_json::to_value(&world.sides).unwrap(),
        json!({"pairs": {"blue": {"red": "friend"}}})
    );
    assert!(
        !text.contains("\"default\""),
        "enemy is the default every world had: {text}"
    );
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, world);
    assert_eq!(
        back.relation("red", "blue"),
        Relation::Friend,
        "either way round"
    );
    assert_eq!(
        back.relation("blue", "green"),
        Relation::Enemy,
        "an unnamed pair: the default"
    );
    assert_eq!(back.relation("blue", "blue"), Relation::Friend);
    assert_eq!(back.side_names(), set(&["blue", "red"]));
    // The default is written where it is not the one every world had, and holds for the
    // pairs not named.
    world.sides.default = Relation::Neutral;
    let text = world.to_json().unwrap();
    assert!(text.contains("\"default\": \"neutral\""), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, world);
    assert_eq!(back.relation("blue", "green"), Relation::Neutral);
    assert_eq!(
        back.relation("blue", "red"),
        Relation::Friend,
        "a named pair stands as named"
    );
    assert!(!back.sides.is_empty());
    // Nothing but the default and no pair: no section again.
    world.sides.pairs.clear();
    world.sides.default = Relation::Enemy;
    assert!(world.sides.is_empty());
    assert!(!world.to_json().unwrap().contains("sides"));
    // A default other than the first one, with no pair, is a section of one line.
    world.sides.default = Relation::Friend;
    let text = world.to_json().unwrap();
    assert!(
        text.contains("\"sides\": {\n    \"default\": \"friend\"\n  }"),
        "{text}"
    );
    assert_eq!(World::from_json(&text).unwrap(), world);
}

#[test]
fn a_pair_is_read_in_either_order_and_said_once() {
    let world = with_sides(
        r#"{"pairs": {"red": {"blue": "neutral"}, "blue": {"green": "friend", "red": "neutral"}}}"#,
    )
    .unwrap();
    // Said under both orders alike: once.
    assert_eq!(
        world.sides.named().collect::<Vec<_>>(),
        [
            ("blue", "green", Relation::Friend),
            ("blue", "red", Relation::Neutral)
        ]
    );
    assert_eq!(world.relation("blue", "red"), Relation::Neutral);
    assert_eq!(world.relation("red", "blue"), Relation::Neutral);
    assert_eq!(world.relation("green", "blue"), Relation::Friend);
    assert_eq!(world.relation("red", "green"), Relation::Enemy);
    assert_eq!(world.sides.sides(), set(&["blue", "green", "red"]));
    assert_eq!(world.side_names(), set(&["blue", "green", "red"]));
    // Written once, the side that sorts first first, so the text is stable.
    let text = world.to_json().unwrap();
    assert_eq!(
        serde_json::to_value(&world.sides).unwrap(),
        json!({"pairs": {"blue": {"green": "friend", "red": "neutral"}}})
    );
    // In the text too, in that order: `blue`'s line, then green, then red.
    let at = |said: &str| {
        text.find(said)
            .unwrap_or_else(|| panic!("{said} not in {text}"))
    };
    assert!(
        at("\"blue\": {") < at("\"green\": \"friend\"")
            && at("\"green\": \"friend\"") < at("\"red\": \"neutral\""),
        "{text}"
    );
    assert_eq!(World::from_json(&text).unwrap(), world);
}

#[test]
fn the_file_names_the_side_of_the_worlds_entities() {
    let mut world = World::new("w", 1);
    world
        .add_entity(of("Blue", "blue", &["player"]))
        .unwrap_or_else(|e| panic!("{e}"));
    world
        .add_entity(of("Red", "", &["enemy", "team:red"]))
        .unwrap_or_else(|e| panic!("{e}"));
    world
        .add_entity(of("Green", "", &["team:green", "team:olive"]))
        .unwrap_or_else(|e| panic!("{e}"));
    world
        .add_entity(of("None", "", &["team:", "civilian"]))
        .unwrap_or_else(|e| panic!("{e}"));
    world.sides.set("red", "partisans", Relation::Friend);
    // A side the world has: one an entity is on (a behaviour's team, else its first `team:`
    // tag), and one the section names.
    assert_eq!(
        world.side_names(),
        set(&["blue", "green", "partisans", "red"])
    );
    for (name, side) in [
        ("Blue", Some("blue")),
        ("Red", Some("red")),
        ("Green", Some("green")),
        ("None", None),
    ] {
        let entity = world
            .entities()
            .find(|e| e.name == name)
            .unwrap_or_else(|| panic!("{name}"));
        assert_eq!(entity.side(), side, "{name}");
    }
}

#[test]
fn the_checks_name_the_field() {
    // A side with itself.
    let e = with_sides(r#"{"pairs": {"blue": {"blue": "enemy"}}}"#)
        .err()
        .unwrap_or_else(|| panic!("a side with itself was accepted"))
        .to_string();
    assert!(e.contains("sides.pairs.blue.blue is"), "{e}");
    assert!(e.contains("its own friend"), "{e}");
    // A pair said twice, differently.
    let e = with_sides(r#"{"pairs": {"blue": {"red": "friend"}, "red": {"blue": "enemy"}}}"#)
        .err()
        .unwrap_or_else(|| panic!("a pair said twice, differently, was accepted"))
        .to_string();
    assert!(
        e.contains("sides.pairs.red.blue") && e.contains("said twice") && e.contains("friend"),
        "{e}"
    );
    // No side's name: empty, or spaces only (kept first, as it sorts first: the section is
    // the field the error names).
    for (sides, value) in [
        (r#"{"pairs": {"": {"red": "friend"}}}"#, "empty"),
        (r#"{"pairs": {"blue": {"  ": "friend"}}}"#, "spaces only"),
    ] {
        let e = with_sides(sides)
            .err()
            .unwrap_or_else(|| panic!("{sides}"))
            .to_string();
        assert!(
            e.contains(&format!("sides.pairs is {value}")),
            "{sides}: {e}"
        );
        assert!(
            e.contains("at least one character other than a space"),
            "{sides}: {e}"
        );
    }
    // A name too long.
    let long = "x".repeat(MAX_NAME_CHARS + 1);
    let e = with_sides(&format!(
        r#"{{"pairs": {{"blue": {{"{long}": "friend"}}}}}}"#
    ))
    .err()
    .unwrap_or_else(|| panic!("a long name was accepted"))
    .to_string();
    assert!(
        e.contains(&format!("sides.pairs.blue.{long} is"))
            && e.contains(&format!("at most {MAX_NAME_CHARS} characters")),
        "{e}"
    );
    // Too many sides among the pairs: a chain of MAX_SIDES + 1 pairs names MAX_SIDES + 2
    // sides.
    let mut pairs = Vec::new();
    for i in 0..=MAX_SIDES {
        pairs.push(format!(r#""s{i:02}": {{"s{:02}": "friend"}}"#, i + 1));
    }
    let too_many = MAX_SIDES + 2;
    let e = with_sides(&format!(r#"{{"pairs": {{{}}}}}"#, pairs.join(", ")))
        .err()
        .unwrap_or_else(|| panic!("{too_many} sides were accepted"))
        .to_string();
    assert!(
        e.contains(&format!("sides.pairs is {too_many} sides"))
            && e.contains(&format!("at most {MAX_SIDES} sides")),
        "{e}"
    );
    // A relation that is not one.
    let e = with_sides(r#"{"pairs": {"blue": {"red": "foe"}}}"#)
        .err()
        .unwrap_or_else(|| panic!("`foe` was accepted"))
        .to_string();
    assert!(
        e.contains("friend") && e.contains("neutral") && e.contains("enemy"),
        "{e}"
    );
    // Pairs as a list, and a key that is none of its two.
    let e = with_sides(r#"{"pairs": ["blue", "red"]}"#)
        .err()
        .unwrap_or_else(|| panic!("a list of pairs"))
        .to_string();
    assert!(e.contains("map"), "{e}");
    let e = with_sides(r#"{"allies": {}}"#)
        .err()
        .unwrap_or_else(|| panic!("a key"))
        .to_string();
    assert!(e.contains("allies"), "{e}");
}

#[test]
fn a_world_is_checked_with_its_sides_and_a_changed_section_again() {
    // A section that breaks a rule is refused by `validate`, and by a change that touches it.
    let mut world = with_sides(r#"{"default": "neutral"}"#).unwrap();
    world
        .sides
        .pairs
        .insert("blue".into(), [("blue".into(), Relation::Enemy)].into());
    let e = world
        .validate()
        .err()
        .unwrap_or_else(|| panic!("accepted"))
        .to_string();
    assert!(e.contains("sides.pairs.blue.blue"), "{e}");
    // A world read typed is checked the same.
    let value = json!({"gamecraft": 1, "name": "w", "seed": 1, "sides": {"default": "neutral"}});
    let document: crate::Document = serde_json::from_value(value).unwrap();
    assert_eq!(
        World::from_document(document).unwrap().sides.default,
        Relation::Neutral
    );
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|n| n.to_string()).collect()
}
