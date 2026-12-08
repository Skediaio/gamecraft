//! The `swim` block of a character: it is written only where it says something, reads back
//! the same, and a number that is not allowed names the field and the nearest valid value.

use crate::limits::{
    SWIM_BREATH_MAX_S, SWIM_FLOAT_DEPTH_MAX_M, SWIM_SPEED_MAX_MPS, SWIM_SPEED_MIN_MPS,
};
use crate::tests::example_world;
use crate::{Character, Component, EntityDraft, EntityId, SWIM_BREATH_DEFAULT_S, Swim, World};
use serde_json::{Value, json};

fn swimmer(swim: Option<Swim>) -> World {
    let mut w = World::new("swim", 1);
    w.add_entity(EntityDraft {
        name: "Frogman".into(),
        components: vec![Component::Character(Character {
            swim,
            ..Character::default()
        })],
        ..EntityDraft::default()
    })
    .unwrap();
    w
}

fn error(w: &mut World) -> String {
    w.validate().unwrap_err().to_string()
}

/// The `swim` block of the one character of the world, as its document writes it.
fn written(w: &World) -> Value {
    let document: Value = serde_json::from_str(&w.to_json().unwrap()).unwrap();
    document["entities"][0]["components"][0]["swim"].clone()
}

/// The one character of the world.
fn character_id(w: &World) -> EntityId {
    w.entities().next().map(|e| e.id).unwrap()
}

fn set_swim(w: &mut World, swim: Swim) {
    let entity = w.entity_mut(character_id(w)).unwrap();
    if let Some(c) = entity.components.iter_mut().find_map(|c| match c {
        Component::Character(c) => Some(c),
        _ => None,
    }) {
        c.swim = Some(swim);
    }
}

#[test]
fn a_block_is_written_only_where_it_says_something_and_reads_back() {
    // Left out: no `swim` in the text, as every world made before.
    let plain = example_world();
    let text = plain.to_json().unwrap();
    assert!(!text.contains("swim"), "{text}");
    // On at the engine's numbers: the switch alone; and it reads back the same.
    let w = swimmer(Some(Swim::on()));
    w.validate().unwrap();
    assert_eq!(written(&w), json!({"enabled": true}));
    let text = w.to_json().unwrap();
    assert_eq!(World::from_json(&text).unwrap(), w);
    // Off with other numbers: the numbers, without the switch.
    let w = swimmer(Some(Swim {
        speed_mps: 1.4,
        breath_s: Some(45.0),
        ..Swim::default()
    }));
    w.validate().unwrap();
    assert_eq!(written(&w), json!({"speed_mps": 1.4, "breath_s": 45.0}));
    let text = w.to_json().unwrap();
    assert_eq!(World::from_json(&text).unwrap(), w);
    // A block that is off at the engine's numbers is an empty object, and the same as one
    // with every field left out.
    let w = swimmer(Some(Swim::default()));
    assert_eq!(written(&w), json!({}));
    let text = w.to_json().unwrap();
    assert_eq!(World::from_json(&text).unwrap(), w);
}

#[test]
fn a_number_that_is_not_allowed_names_the_field_and_the_range() {
    // (An entity is checked as it is added, so the bad numbers are put in afterwards.)
    let mut w = swimmer(Some(Swim::on()));
    set_swim(
        &mut w,
        Swim {
            speed_mps: 0.0,
            ..Swim::on()
        },
    );
    let e = error(&mut w);
    assert!(
        e.contains("character.swim.speed_mps")
            && e.contains(&format!("{SWIM_SPEED_MIN_MPS} to {SWIM_SPEED_MAX_MPS}")),
        "{e}"
    );
    // A speed that is not a finite number is refused the same way.
    set_swim(
        &mut w,
        Swim {
            speed_mps: f64::NAN,
            ..Swim::on()
        },
    );
    let e = error(&mut w);
    assert!(e.contains("character.swim.speed_mps"), "{e}");
    // Too deep for the range...
    set_swim(
        &mut w,
        Swim {
            float_depth_m: SWIM_FLOAT_DEPTH_MAX_M + 1.0,
            ..Swim::on()
        },
    );
    let e = error(&mut w);
    assert!(e.contains("character.swim.float_depth_m"), "{e}");
    // ...and deeper than the eye is high: the eye must stay above the surface. The error names
    // the eye height, the nearest valid value.
    set_swim(
        &mut w,
        Swim {
            float_depth_m: 1.65,
            ..Swim::on()
        },
    );
    let e = error(&mut w);
    assert!(
        e.contains("character.swim.float_depth_m")
            && e.contains("eye_height_m 1.65")
            && e.contains("diving"),
        "{e}"
    );
    // Just under the eye height is allowed.
    set_swim(
        &mut w,
        Swim {
            float_depth_m: 1.6,
            breath_s: Some(SWIM_BREATH_MAX_S + 1.0),
            ..Swim::on()
        },
    );
    let e = error(&mut w);
    assert!(e.contains("character.swim.breath_s"), "{e}");
    set_swim(
        &mut w,
        Swim {
            float_depth_m: 1.6,
            breath_s: Some(30.0),
            ..Swim::on()
        },
    );
    w.validate().unwrap();
    // The ends of the ranges are allowed.
    set_swim(
        &mut w,
        Swim {
            enabled: true,
            speed_mps: SWIM_SPEED_MAX_MPS,
            float_depth_m: SWIM_FLOAT_DEPTH_MAX_M,
            breath_s: Some(SWIM_BREATH_MAX_S),
        },
    );
    assert!(
        error(&mut w).contains("eye_height_m"),
        "five metres under the surface is under the eye too"
    );
    set_swim(
        &mut w,
        Swim {
            enabled: true,
            speed_mps: SWIM_SPEED_MIN_MPS,
            float_depth_m: 0.1,
            breath_s: Some(0.1),
        },
    );
    w.validate().unwrap();
}

#[test]
fn the_breath_is_the_blocks_number_or_the_engines() {
    // Left out: the engine's half a minute.
    assert_eq!(Swim::default().breath_capacity(), SWIM_BREATH_DEFAULT_S);
    assert_eq!(Swim::on().breath_capacity(), SWIM_BREATH_DEFAULT_S);
    // Given: that number, whatever it is, on or off.
    let given = Swim {
        breath_s: Some(40.0),
        ..Swim::default()
    };
    assert_eq!(given.breath_capacity(), 40.0);
    assert_eq!(
        Swim {
            breath_s: Some(0.1),
            ..Swim::on()
        }
        .breath_capacity(),
        0.1
    );
    // Nothing sensible (which the document refuses, but a world built in code may hold): the
    // engine's number, never 0 and never a number that is not one, so a tick of it is a
    // number too.
    for odd in [0.0, -5.0, f64::NAN, f64::INFINITY] {
        assert_eq!(
            Swim {
                breath_s: Some(odd),
                ..Swim::on()
            }
            .breath_capacity(),
            SWIM_BREATH_DEFAULT_S,
            "{odd}"
        );
    }
}
