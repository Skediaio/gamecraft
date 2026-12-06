//! `environment.ambient_occlusion` in the document: written only when the world says it, a
//! world that says nothing reads as it did, and any other value is refused.

use crate::{Environment, World};

#[test]
fn a_world_that_says_nothing_has_no_word_and_its_word_is_its_own() {
    assert_eq!(Environment::default().ambient_occlusion, None);
    for word in [true, false] {
        let said = Environment {
            ambient_occlusion: Some(word),
            ..Environment::default()
        };
        assert!(said.validate().is_ok(), "{word}");
        let mut world = World::new("corners", 1);
        world.environment = said.clone();
        let back = World::from_json(&world.to_json().unwrap()).unwrap();
        assert_eq!(back.environment.ambient_occlusion, Some(word));
    }
}

#[test]
fn a_document_of_before_keeps_its_text_and_one_that_says_it_is_read() {
    let text = r#"{"gamecraft": 1, "name": "Corners", "environment": {"time_of_day_h": 15.0}}"#;
    let world = World::from_json(text).unwrap();
    let again = world.to_json().unwrap();
    assert!(again.contains(r#""time_of_day_h": 15.0"#), "{again}");
    assert!(!again.contains("ambient_occlusion"), "{again}");
    for word in ["true", "false"] {
        let set = World::from_json(&format!(
            r#"{{"gamecraft": 1, "name": "Corners", "environment": {{"ambient_occlusion": {word}}}}}"#
        ))
        .unwrap();
        assert!(
            set.to_json()
                .unwrap()
                .contains(&format!(r#""ambient_occlusion": {word}"#)),
            "the word {word} is written back"
        );
    }
    // A document that gives it something else is refused, as every environment field is (the
    // parser's sentence: the type expected and the place in the file). The command names the
    // field (gamecraft-engine, environment.set).
    let why = World::from_json(
        r#"{"gamecraft": 1, "name": "Corners", "environment": {"ambient_occlusion": "on"}}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(
        why.contains("not valid") && why.contains("boolean") && why.contains("line 1"),
        "{why}"
    );
}
