//! `side.relation` (`docs/design/ai.md`, *Sides*): how two sides stand to each other is set
//! by a command, on the document (one undo step) and on a running world (journaled, the
//! document untouched); what it refuses names the parameter and the nearest side; a character
//! that sees an enemy reacts from the next tick; `world.inspect` and `gm.overview` show the
//! relations; every example runs and is one exact undo step.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{refuse, undo_depth};
use gamecraft_engine::Session;
use gamecraft_world::{Relation, World};
use serde_json::{Value, json};

const BLUE: u64 = 1;
const RED: u64 = 2;

/// A flat field at noon: Blue, a blue guard at [0, 10] facing north; Red, a red guard at
/// [0, -10] facing south, both with a launcher that takes no health (they fight as long as
/// a test needs) and a reaction time of half a second, 20 m apart in each other's view; Olive, a character tagged `team:olive` without a behaviour;
/// and Civ, a character without a side. Blue and Red are friends in the document.
fn field(friends: bool) -> Session {
    let mut world = World::new("Field", 3);
    world.terrain = Some(gamecraft_world::Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..gamecraft_world::Terrain::default()
    });
    world.environment.time_of_day_h = 12.0;
    if friends {
        world.sides.set("blue", "red", Relation::Friend);
    }
    let guard = |name: &str, team: &str, at: [f64; 2], yaw_deg: f64| gamecraft_world::EntityDraft {
        name: name.into(),
        position: [at[0], 0.0, at[1]],
        rotation_y_deg: yaw_deg,
        components: serde_json::from_value(json!([
            {"type": "character"},
            {"type": "health", "armor": 1000000000},
            {"type": "launcher", "muzzle_velocity_mps": 800, "dispersion_mrad": 0, "rate_s": 1,
             "magazine": 5, "damage_per_joule": 0},
            {"type": "behaviour", "mode": "guard", "team": team, "reaction_s": 0.5}
        ]))
        .unwrap(),
        ..gamecraft_world::EntityDraft::default()
    };
    world
        .add_entity(guard("Blue", "blue", [0.0, 10.0], 0.0))
        .unwrap();
    world
        .add_entity(guard("Red", "red", [0.0, -10.0], 180.0))
        .unwrap();
    world
        .add_entity(gamecraft_world::EntityDraft {
            name: "Olive".into(),
            position: [30.0, 0.0, 0.0],
            components: serde_json::from_value(json!([
                {"type": "character"},
                {"type": "tags", "tags": ["team:olive"]}
            ]))
            .unwrap(),
            ..gamecraft_world::EntityDraft::default()
        })
        .unwrap();
    world
        .add_entity(gamecraft_world::EntityDraft {
            name: "Civ".into(),
            position: [-30.0, 0.0, 0.0],
            components: serde_json::from_value(json!([{"type": "character"}])).unwrap(),
            ..gamecraft_world::EntityDraft::default()
        })
        .unwrap();
    Session::new(world)
}

fn ok(s: &mut Session, c: &str, p: Value) -> Value {
    s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"))
}

fn standing(s: &Session, a: &str, b: &str) -> Value {
    let overview = ok(&mut s.clone(), "gm.overview", json!({}));
    overview["relations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| (r["a"] == a && r["b"] == b) || (r["a"] == b && r["b"] == a))
        .map(|r| r["relation"].clone())
        .unwrap_or_else(|| panic!("no relation {a} {b} in {overview}"))
}

/// The state of the character `id` while the world plays, as `gm.overview` says it.
fn state(s: &mut Session, id: u64) -> String {
    let overview = ok(s, "gm.overview", json!({}));
    overview["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .map(|c| c["state"].as_str().unwrap_or_default().to_string())
        .unwrap_or_else(|| panic!("no character {id} in {overview}"))
}

#[test]
fn side_relation_sets_a_pair_both_ways_and_is_one_undo_step() {
    let mut s = field(false);
    assert_eq!(
        ok(
            &mut s,
            "side.relation",
            json!({"a": "blue", "b": "red", "relation": "friend"})
        ),
        json!({"a": "blue", "b": "red", "relation": "friend", "was": "enemy"})
    );
    assert_eq!(s.document().relation("blue", "red"), Relation::Friend);
    assert_eq!(
        s.document().relation("red", "blue"),
        Relation::Friend,
        "both ways"
    );
    assert_eq!(
        s.document().relation("blue", "olive"),
        Relation::Enemy,
        "an unnamed pair"
    );
    assert_eq!(s.document().relation("blue", "blue"), Relation::Friend);
    // The file holds the pair once, the side that sorts first first.
    let text = s.document().to_json().unwrap();
    assert!(
        text.contains("\"blue\": {\n        \"red\": \"friend\"\n      }"),
        "{text}"
    );
    assert!(!text.contains("\"default\""), "{text}");
    // The other way round is the same pair, and says what it was.
    assert_eq!(
        ok(
            &mut s,
            "side.relation",
            json!({"a": "red", "b": "blue", "relation": "neutral"})
        ),
        json!({"a": "red", "b": "blue", "relation": "neutral", "was": "friend"})
    );
    assert_eq!(s.document().relation("blue", "red"), Relation::Neutral);
    // `world.inspect` shows the section as the document holds it.
    let world = ok(&mut s, "world.inspect", json!({}));
    assert_eq!(
        world["sides"],
        json!({"default": "enemy", "pairs": [{"a": "blue", "b": "red", "relation": "neutral"}]})
    );
    // A side a character is on only by its tag, and the default: the world with neither.
    ok(
        &mut s,
        "side.relation",
        json!({"a": "olive", "b": "red", "relation": "friend"}),
    );
    // One undo step each; the last one takes the pair back to what it was.
    let depth = undo_depth(&s);
    assert_eq!(depth, 3, "one step per command");
    s.undo().unwrap();
    assert_eq!(s.document().relation("olive", "red"), Relation::Enemy);
    assert_eq!(s.document().relation("blue", "red"), Relation::Neutral);
    s.undo().unwrap();
    assert_eq!(s.document().relation("blue", "red"), Relation::Friend);
    s.undo().unwrap();
    assert!(s.document().sides.is_empty(), "back to the world as it was");
    assert_eq!(s.document().relation("blue", "red"), Relation::Enemy);
}

#[test]
fn the_file_loads_with_the_defaults_and_side_relation_changes_it() {
    // A document of an engine without the section: the defaults, and the text unchanged.
    let s = field(false);
    assert!(s.document().sides.is_empty());
    assert!(!s.document().to_json().unwrap().contains("sides"));
    // A world whose file says the pair: loaded as it says.
    let text = s.document().to_json().unwrap();
    let with_sides = text.replace(
        "\"entities\": [",
        "\"sides\": {\"default\": \"neutral\", \"pairs\": {\"blue\": {\"red\": \"friend\"}}},\n  \"entities\": [",
    );
    let world = World::from_json(&with_sides).unwrap();
    assert_eq!(world.relation("blue", "red"), Relation::Friend);
    assert_eq!(
        world.relation("blue", "olive"),
        Relation::Neutral,
        "the default of the file"
    );
    let mut s = Session::new(world);
    assert_eq!(
        ok(
            &mut s,
            "side.relation",
            json!({"a": "blue", "b": "olive", "relation": "enemy"})
        ),
        json!({"a": "blue", "b": "olive", "relation": "enemy", "was": "neutral"})
    );
}

#[test]
fn side_relation_refuses_naming_the_parameter_and_the_nearest_side() {
    let mut s = field(false);
    refuse(
        &mut s,
        "side.relation",
        json!({"a": "bleu", "b": "red", "relation": "friend"}),
        &[
            "side.relation: bad parameters: `a` is \"bleu\"",
            "did you mean \"blue\"?",
            "the sides are: blue, olive, red",
        ],
    );
    refuse(
        &mut s,
        "side.relation",
        json!({"a": "blue", "b": "none", "relation": "friend"}),
        &["`b` is \"none\"", "the sides are: blue, olive, red"],
    );
    // No side: a character without one is nobody's friend or enemy.
    refuse(
        &mut s,
        "side.relation",
        json!({"a": "civ", "b": "red", "relation": "friend"}),
        &["`a` is \"civ\"", "the sides are: blue, olive, red"],
    );
    // A side with itself.
    refuse(
        &mut s,
        "side.relation",
        json!({"a": "blue", "b": "blue", "relation": "enemy"}),
        &[
            "`b` is \"blue\"",
            "its own friend",
            "another side: olive, red",
        ],
    );
    // A relation that is not one, a parameter missing, one nobody knows.
    refuse(
        &mut s,
        "side.relation",
        json!({"a": "blue", "b": "red", "relation": "foe"}),
        &["`relation` must be one of \"friend\", \"neutral\", \"enemy\", got \"foe\""],
    );
    refuse(
        &mut s,
        "side.relation",
        json!({"a": "blue", "relation": "friend"}),
        &["missing `b`"],
    );
    refuse(
        &mut s,
        "side.relation",
        json!({"a": "blue", "b": "red", "relation": "friend", "c": "green"}),
        &["unknown parameter `c`"],
    );
    // A world without any side says so.
    let mut empty = Session::new(World::new("Empty", 1));
    refuse(
        &mut empty,
        "side.relation",
        json!({"a": "blue", "b": "red", "relation": "friend"}),
        &[
            "`a` is \"blue\"",
            "no character is of a side and the `sides` section names none",
        ],
    );
}

#[test]
fn a_relation_set_while_the_world_plays_is_journaled_and_reacted_to_from_the_next_tick() {
    let mut s = field(true);
    ok(&mut s, "sim.start", json!({}));
    ok(&mut s, "sim.step", json!({"ticks": 60}));
    assert_eq!(state(&mut s, BLUE), "guard", "friends: nobody reacts");
    assert_eq!(state(&mut s, RED), "guard");
    assert_eq!(standing(&s, "blue", "red"), "friend");
    let document = s.document().clone();
    let before = s.journal().unwrap().entries.len();
    // Enemies while the world plays: the running world, not the document; in the journal.
    assert_eq!(
        ok(
            &mut s,
            "side.relation",
            json!({"a": "blue", "b": "red", "relation": "enemy"})
        ),
        json!({"a": "blue", "b": "red", "relation": "enemy", "was": "friend"})
    );
    assert_eq!(*s.document(), document, "the document is untouched");
    assert_eq!(s.document().relation("blue", "red"), Relation::Friend);
    assert_eq!(
        s.live().unwrap().world().relation("blue", "red"),
        Relation::Enemy
    );
    assert_eq!(standing(&s, "blue", "red"), "enemy");
    let sent: Vec<(String, Value)> = s
        .journal()
        .unwrap()
        .entries
        .iter()
        .skip(before)
        .map(|e| (e.command.clone(), e.params.clone()))
        .collect();
    assert_eq!(
        sent,
        vec![(
            "side.relation".to_string(),
            json!({"a": "blue", "b": "red", "relation": "enemy"})
        )]
    );
    ok(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(state(&mut s, BLUE), "alert", "from the next tick");
    assert_eq!(state(&mut s, RED), "alert");
    ok(&mut s, "sim.step", json!({"ticks": 60}));
    assert_eq!(state(&mut s, BLUE), "engage");
    assert_eq!(state(&mut s, RED), "engage");
    // Friends again: from the next tick nobody fights, and it searches where the other was.
    ok(
        &mut s,
        "side.relation",
        json!({"a": "red", "b": "blue", "relation": "friend"}),
    );
    ok(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(state(&mut s, BLUE), "search");
    assert_eq!(state(&mut s, RED), "search");
    assert_eq!(standing(&s, "red", "blue"), "friend");
    // No undo while the world plays; the document still as it was.
    assert!(s.run("edit.undo", &json!({})).is_err());
    assert_eq!(*s.document(), document);
    // The overview lists every two sides, with no side left out.
    let overview = ok(&mut s, "gm.overview", json!({}));
    assert_eq!(
        overview["relations"],
        json!([
            {"a": "blue", "b": "olive", "relation": "enemy"},
            {"a": "blue", "b": "red", "relation": "friend"},
            {"a": "olive", "b": "red", "relation": "enemy"}
        ])
    );
}

#[test]
fn gm_overview_lists_every_two_sides_and_one_only_the_section_names() {
    // A side only the `sides` section names, as a pack's file gives it: listed among the
    // relations, counted among no characters, and a side the command takes.
    let mut world = field(false).document().clone();
    world.sides.set("blue", "partisans", Relation::Friend);
    let mut s = Session::new(world);
    let overview = ok(&mut s, "gm.overview", json!({}));
    assert_eq!(
        overview["teams"],
        json!([
            {"team": "blue", "alive": 1, "down": 0},
            {"team": "olive", "alive": 1, "down": 0},
            {"team": "red", "alive": 1, "down": 0},
            {"team": null, "alive": 1, "down": 0}
        ])
    );
    assert_eq!(
        overview["relations"],
        json!([
            {"a": "blue", "b": "olive", "relation": "enemy"},
            {"a": "blue", "b": "partisans", "relation": "friend"},
            {"a": "blue", "b": "red", "relation": "enemy"},
            {"a": "olive", "b": "partisans", "relation": "enemy"},
            {"a": "olive", "b": "red", "relation": "enemy"},
            {"a": "partisans", "b": "red", "relation": "enemy"}
        ])
    );
    assert_eq!(
        ok(
            &mut s,
            "side.relation",
            json!({"a": "partisans", "b": "red", "relation": "neutral"})
        ),
        json!({"a": "partisans", "b": "red", "relation": "neutral", "was": "enemy"})
    );
}
