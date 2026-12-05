//! The `jump` block of a character: it is written only where it says something, reads back
//! the same, and a number that is not allowed names the field and the nearest valid value.

use crate::limits::{JUMP_COYOTE_MAX_TICKS, JUMP_GRAVITY_MAX_MPS2, JUMP_GRAVITY_MIN_MPS2};
use crate::tests::example_world;
use crate::{Character, Component, EntityDraft, EntityId, Jump, World};
use serde_json::{Value, json};

fn jumper(jump: Option<Jump>) -> World {
    let mut w = World::new("jump", 1);
    w.add_entity(EntityDraft {
        name: "Hopper".into(),
        components: vec![Component::Character(Character {
            jump,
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

/// The `jump` block of the one character of the world, as its document writes it.
fn written(w: &World) -> Value {
    let document: Value = serde_json::from_str(&w.to_json().unwrap()).unwrap();
    document["entities"][0]["components"][0]["jump"].clone()
}

fn character_id(w: &World) -> EntityId {
    w.entities().next().map(|e| e.id).unwrap()
}

fn set_jump(w: &mut World, jump: Jump) {
    let entity = w.entity_mut(character_id(w)).unwrap();
    if let Some(c) = entity.components.iter_mut().find_map(|c| match c {
        Component::Character(c) => Some(c),
        _ => None,
    }) {
        c.jump = Some(jump);
    }
}

#[test]
fn a_block_is_written_only_where_it_says_something_and_reads_back() {
    // Left out: no `jump` in the text, as every world made before.
    let plain = example_world();
    let text = plain.to_json().unwrap();
    assert!(!text.contains("\"jump\""), "{text}");
    // A platformer's block reads back the same.
    let w = jumper(Some(Jump::new(8, 28.0, 20.0)));
    w.validate().unwrap();
    assert_eq!(
        written(&w),
        json!({"coyote_ticks": 8, "rise_gravity_mps2": 28.0, "fall_gravity_mps2": 20.0})
    );
    let text = w.to_json().unwrap();
    assert_eq!(World::from_json(&text).unwrap(), w);
    // A grace alone.
    let w = jumper(Some(Jump {
        coyote_ticks: 5,
        ..Jump::default()
    }));
    w.validate().unwrap();
    assert_eq!(written(&w), json!({"coyote_ticks": 5}));
    let text = w.to_json().unwrap();
    assert_eq!(World::from_json(&text).unwrap(), w);
    // A block that says nothing is an empty object, and reads back as one left out would.
    let w = jumper(Some(Jump::default()));
    assert_eq!(written(&w), json!({}));
    let text = w.to_json().unwrap();
    assert_eq!(World::from_json(&text).unwrap(), w);
}

#[test]
fn a_number_that_is_not_allowed_names_the_field_and_the_range() {
    // (An entity is checked as it is added, so the bad numbers are put in afterwards.)
    let mut w = jumper(Some(Jump::default()));
    set_jump(
        &mut w,
        Jump {
            coyote_ticks: JUMP_COYOTE_MAX_TICKS + 1,
            ..Jump::default()
        },
    );
    let e = error(&mut w);
    assert!(
        e.contains("character.jump.coyote_ticks") && e.contains(&JUMP_COYOTE_MAX_TICKS.to_string()),
        "{e}"
    );
    set_jump(
        &mut w,
        Jump {
            coyote_ticks: JUMP_COYOTE_MAX_TICKS,
            rise_gravity_mps2: Some(0.0),
            ..Jump::default()
        },
    );
    let e = error(&mut w);
    assert!(
        e.contains("character.jump.rise_gravity_mps2")
            && e.contains(&format!(
                "{JUMP_GRAVITY_MIN_MPS2} to {JUMP_GRAVITY_MAX_MPS2}"
            )),
        "{e}"
    );
    set_jump(
        &mut w,
        Jump {
            coyote_ticks: JUMP_COYOTE_MAX_TICKS,
            rise_gravity_mps2: Some(28.0),
            fall_gravity_mps2: Some(f64::NAN),
        },
    );
    let e = error(&mut w);
    assert!(e.contains("character.jump.fall_gravity_mps2"), "{e}");
    // The ends of the ranges are allowed.
    set_jump(
        &mut w,
        Jump {
            coyote_ticks: JUMP_COYOTE_MAX_TICKS,
            rise_gravity_mps2: Some(JUMP_GRAVITY_MAX_MPS2),
            fall_gravity_mps2: Some(JUMP_GRAVITY_MIN_MPS2),
        },
    );
    w.validate().unwrap();
}
