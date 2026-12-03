//! The dark night in the document: `environment.dark_night` is written only when the world
//! says it, and a world that says nothing has dark nights where its clock runs.

use crate::{Date, Environment, World};
use serde_json::{Value, json};

#[test]
fn a_dark_night_is_written_only_when_the_world_says_it() {
    let plain: Value = serde_json::to_value(Environment::default()).unwrap();
    assert!(plain.get("dark_night").is_none(), "{plain}");
    let mut env = Environment {
        dark_night: Some(true),
        ..Environment::default()
    };
    assert_eq!(
        serde_json::to_value(&env).unwrap()["dark_night"],
        json!(true)
    );
    env.dark_night = Some(false);
    assert_eq!(
        serde_json::to_value(&env).unwrap()["dark_night"],
        json!(false)
    );
    let back: Environment = serde_json::from_value(json!({"dark_night": false})).unwrap();
    assert_eq!(back.dark_night, Some(false));
    let unset: Environment = serde_json::from_value(json!({})).unwrap();
    assert_eq!(unset.dark_night, None);
}

#[test]
fn the_night_is_dark_by_default_where_the_clock_runs() {
    let mut env = Environment::default();
    assert!(
        !env.night_is_dark(),
        "a world without a clock keeps the night sky's floor"
    );
    env.time_scale = 2.0;
    assert!(env.night_is_dark(), "a clock that runs without a date");
    env.time_scale = 1.0;
    env.date = Some(Date::parse("2004-10-28").unwrap());
    assert!(env.night_is_dark(), "a world with a date");
    // The world's word wins over the rule, both ways.
    env.dark_night = Some(false);
    assert!(!env.night_is_dark());
    env.date = None;
    env.dark_night = Some(true);
    assert!(env.night_is_dark());
    // The rule is asked again once the word is taken back.
    env.dark_night = None;
    assert!(!env.night_is_dark());
}

#[test]
fn a_document_of_before_keeps_its_text_and_one_that_says_it_is_read() {
    let text = r#"{"gamecraft": 1, "name": "Night", "environment": {"time_of_day_h": 22.0}}"#;
    let world = World::from_json(text).unwrap();
    assert_eq!(world.environment.dark_night, None);
    let again = world.to_json().unwrap();
    assert!(again.contains(r#""time_of_day_h": 22.0"#), "{again}");
    assert!(!again.contains("dark_night"), "{again}");
    let set = World::from_json(
        r#"{"gamecraft": 1, "name": "Night", "environment": {"dark_night": true}}"#,
    )
    .unwrap();
    assert_eq!(set.environment.dark_night, Some(true));
    assert!(set.to_json().unwrap().contains(r#""dark_night": true"#));
    // A document that gives it something else is refused, as every environment field is
    // (the parser's sentence, with the place in the file).
    let why = World::from_json(
        r#"{"gamecraft": 1, "name": "Night", "environment": {"dark_night": "yes"}}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(
        why.contains("not valid") && why.contains("boolean"),
        "{why}"
    );
}

#[test]
fn a_ground_albedo_is_written_only_when_set_and_round_trips() {
    let mut world = World::new("bounce", 1);
    assert!(!world.to_json().unwrap().contains("ground_albedo"));
    world.environment.ground_albedo = Some([0.45, 0.36, 0.25]);
    let text = world.to_json().unwrap();
    assert!(text.contains("ground_albedo"), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(back.environment.ground_albedo, Some([0.45, 0.36, 0.25]));
    // A refused value names the field and the range, per component.
    let bad = text.replace("0.36", "1.2");
    let err = World::from_json(&bad).unwrap_err().to_string();
    assert!(
        err.contains("environment.ground_albedo[1]") && err.contains("0 to 1"),
        "{err}"
    );
}
