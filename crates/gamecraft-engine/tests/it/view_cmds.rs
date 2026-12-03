//! `view.set`, and what `world.inspect` says of the view.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{example, playing, refuse};
use gamecraft_engine::Session;
use gamecraft_world::{View, ViewMode};
use serde_json::{Value, json};

/// The view as `view.set` and `world.inspect` answer it: every field, spelled as a file does.
fn shown(start: &str, third_person: bool, crosshair: bool) -> Value {
    shown_with(start, third_person, crosshair, false)
}

/// [`shown`] with the game master's switch too.
fn shown_with(start: &str, third_person: bool, crosshair: bool, game_master: bool) -> Value {
    json!({"start": start, "third_person": third_person, "crosshair": crosshair,
           "game_master": game_master})
}

/// A realism-first game's rule: through the character's eyes only, no crosshair.
fn strict() -> View {
    View {
        start: ViewMode::FirstPerson,
        third_person: false,
        crosshair: false,
        game_master: false,
        hud_profiles: Vec::new(),
    }
}

#[test]
fn view_set_changes_only_the_fields_given_and_shows_the_view() {
    let mut s = example();
    assert_eq!(s.document().view, View::default());
    assert!(!s.document().to_json().unwrap().contains("\"view\""));
    let r = s
        .run("view.set", &json!({"start": "first_person"}))
        .unwrap();
    assert_eq!(r, json!({"view": shown("first_person", true, true)}), "{r}");
    assert_eq!(s.document().view, View::starting(ViewMode::FirstPerson));
    let r = s
        .run(
            "view.set",
            &json!({"third_person": false, "crosshair": false}),
        )
        .unwrap();
    assert_eq!(
        r,
        json!({"view": shown("first_person", false, false)}),
        "{r}"
    );
    assert_eq!(s.document().view, strict());
    assert!(s.document().to_json().unwrap().contains("\"view\""));
    // Nothing given: nothing changes, and the view is shown.
    let r = s.run("view.set", &json!({})).unwrap();
    assert_eq!(r, json!({"view": shown("first_person", false, false)}));
    assert_eq!(s.document().view, strict());
    // Back to the default: the document's text has no view again.
    let r = s
        .run(
            "view.set",
            &json!({"start": "third_person", "third_person": true, "crosshair": true}),
        )
        .unwrap();
    assert_eq!(r, json!({"view": shown("third_person", true, true)}));
    assert_eq!(s.document().view, View::default());
    assert!(!s.document().to_json().unwrap().contains("\"view\""));
    // Each run that changes something is one undo step; a run that changes nothing is none.
    assert_eq!(s.revision(), 3);
    s.undo().unwrap();
    assert_eq!(s.document().view, strict());
    s.undo().unwrap();
    assert_eq!(
        s.document().view,
        View {
            start: ViewMode::FirstPerson,
            ..View::default()
        }
    );
    s.undo().unwrap();
    assert_eq!(
        s.document().view,
        View::default(),
        "the world it began with"
    );
    assert!(!s.can_undo());
    s.redo().unwrap();
    assert_eq!(
        s.document().view,
        View {
            start: ViewMode::FirstPerson,
            ..View::default()
        }
    );
}

#[test]
fn view_set_refuses_what_is_not_a_view() {
    let mut s = example();
    refuse(
        &mut s,
        "view.set",
        json!({"start": "second"}),
        &["`start` must be one of \"first_person\", \"third_person\", got \"second\""],
    );
    refuse(
        &mut s,
        "view.set",
        json!({"start": "first"}),
        &["`start` must be one of", "first_person"],
    );
    refuse(
        &mut s,
        "view.set",
        json!({"start": 3}),
        &["`start` must be string"],
    );
    refuse(
        &mut s,
        "view.set",
        json!({"third_person": "no"}),
        &["`third_person` must be boolean"],
    );
    refuse(
        &mut s,
        "view.set",
        json!({"crosshair": 0}),
        &["`crosshair` must be boolean"],
    );
    // The rule: the default start is the third person, which may not be forbidden then.
    refuse(
        &mut s,
        "view.set",
        json!({"third_person": false}),
        &[
            "view.start is third person",
            "`view.third_person` is false",
            "`first_person`",
        ],
    );
    refuse(
        &mut s,
        "view.set",
        json!({"start": "third_person", "third_person": false}),
        &["view.start is third person"],
    );
    refuse(
        &mut s,
        "view.set",
        json!({"star": "first_person"}),
        &["did you mean `start`"],
    );
}

#[test]
fn the_game_master_is_off_by_default_and_the_rule_turns_it_on() {
    let mut s = example();
    assert!(!s.document().view.game_master);
    assert!(
        !s.document().to_json().unwrap().contains("game_master"),
        "nothing is written for the default"
    );
    let r = s.run("view.set", &json!({"game_master": true})).unwrap();
    assert_eq!(
        r,
        json!({"view": shown_with("third_person", true, true, true)}),
        "{r}"
    );
    let text = s.document().to_json().unwrap();
    assert!(
        text.contains("\"view\": {\n    \"game_master\": true\n  }"),
        "{text}"
    );
    refuse(
        &mut s,
        "view.set",
        json!({"game_master": "yes"}),
        &["`game_master` must be boolean"],
    );
    // On the running world as on the document; the document waits for `keep`.
    let mut p = playing();
    p.run("view.set", &json!({"game_master": true})).unwrap();
    assert!(p.current_world().view.game_master);
    assert!(!p.document().view.game_master);
    let inspect = p.run("world.inspect", &json!({"entities": false})).unwrap();
    assert_eq!(inspect["view"]["game_master"], json!(true));
    // Off again: the view is the default, and the text has no view.
    let r = s.run("view.set", &json!({"game_master": false})).unwrap();
    assert_eq!(r, json!({"view": shown("third_person", true, true)}));
    assert_eq!(s.document().view, View::default());
}

#[test]
fn view_set_runs_on_the_running_world_and_leaves_the_document_until_kept() {
    let mut s = playing();
    let r = s
        .run(
            "view.set",
            &json!({"start": "first_person", "third_person": false}),
        )
        .unwrap();
    assert_eq!(r["view"]["start"], json!("first_person"));
    assert_eq!(
        s.current_world().view,
        View {
            start: ViewMode::FirstPerson,
            third_person: false,
            crosshair: true,
            game_master: false,
            hud_profiles: Vec::new(),
        }
    );
    assert_eq!(s.document().view, View::default(), "the document waits");
    let inspect = s.run("world.inspect", &json!({"entities": false})).unwrap();
    assert_eq!(
        inspect["view"],
        shown("first_person", false, true),
        "{inspect}"
    );
    // The world shown now forbids the third person: it cannot be told to start in it.
    refuse(
        &mut s,
        "view.set",
        json!({"start": "third_person"}),
        &["view.start is third person"],
    );
    s.run("view.set", &json!({"crosshair": false})).unwrap();
    let inspect = s.run("world.inspect", &json!({"entities": false})).unwrap();
    assert_eq!(inspect["view"], shown("first_person", false, false));
}

#[test]
fn inspect_shows_the_view_of_a_world_that_says_nothing_about_it() {
    let mut s = Session::new(gamecraft_world::World::new("Bare", 1));
    let inspect = s.run("world.inspect", &json!({"entities": false})).unwrap();
    assert_eq!(inspect["view"], shown("third_person", true, true));
}
