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
        camera: None,
        fov_y_deg: gamecraft_world::VIEW_FOV_DEFAULT_DEG,
        turn_based: false,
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
            camera: None,
            fov_y_deg: gamecraft_world::VIEW_FOV_DEFAULT_DEG,
            turn_based: false,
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
fn the_field_of_view_is_the_worlds_and_is_shown_only_where_it_is_set() {
    let mut s = example();
    assert_eq!(s.document().view.fov_y_deg, 70.0);
    assert!(!s.document().to_json().unwrap().contains("fov_y_deg"));
    let r = s.run("view.set", &json!({"fov_y_deg": 90})).unwrap();
    let mut said = shown("third_person", true, true);
    said["fov_y_deg"] = json!(90.0);
    assert_eq!(r, json!({"view": said}), "{r}");
    assert_eq!(
        s.document().view,
        View {
            fov_y_deg: 90.0,
            ..View::default()
        }
    );
    let text = s.document().to_json().unwrap();
    assert!(
        text.contains("\"view\": {\n    \"fov_y_deg\": 90.0\n  }"),
        "{text}"
    );
    // With the other keys, in the file and in the answer.
    let r = s
        .run(
            "view.set",
            &json!({"start": "first_person", "crosshair": false}),
        )
        .unwrap();
    let mut said = shown("first_person", true, false);
    said["fov_y_deg"] = json!(90.0);
    assert_eq!(r, json!({"view": said}), "{r}");
    let text = s.document().to_json().unwrap();
    assert!(
        text.contains(
            "\"view\": {\n    \"start\": \"first_person\",\n    \"crosshair\": false,\n    \
             \"fov_y_deg\": 90.0\n  }"
        ),
        "{text}"
    );
    // On the running world as on the document; the document waits for `keep`.
    let mut p = playing();
    p.run("view.set", &json!({"fov_y_deg": 110})).unwrap();
    assert_eq!(p.current_world().view.fov_y_deg, 110.0);
    assert_eq!(p.document().view.fov_y_deg, 70.0, "the document waits");
    let inspect = p.run("world.inspect", &json!({"entities": false})).unwrap();
    assert_eq!(inspect["view"]["fov_y_deg"], json!(110.0), "{inspect}");
    // Each change is one undo step; the same value again is none.
    let revision = s.revision();
    s.run("view.set", &json!({"fov_y_deg": 90})).unwrap();
    assert_eq!(s.revision(), revision);
    s.run("view.set", &json!({"fov_y_deg": 45})).unwrap();
    assert_eq!(s.revision(), revision + 1);
    s.undo().unwrap();
    assert_eq!(s.document().view.fov_y_deg, 90.0);
    // Back to the default: not shown, not written; the view it began with.
    let r = s.run("view.set", &json!({"fov_y_deg": 70})).unwrap();
    assert_eq!(
        r,
        json!({"view": shown("first_person", true, false)}),
        "{r}"
    );
    assert_eq!(s.document().view.fov_y_deg, 70.0);
    assert!(!s.document().to_json().unwrap().contains("fov_y_deg"));
}

#[test]
fn view_set_refuses_a_field_of_view_a_camera_cannot_have() {
    let mut s = example();
    for (bad, said) in [(json!(200), "200"), (json!(29.5), "29.5"), (json!(0), "0")] {
        refuse(
            &mut s,
            "view.set",
            json!({"fov_y_deg": bad}),
            &[
                "view.fov_y_deg",
                &format!("is {said}; it must be a finite number from 30 to 120 degrees"),
            ],
        );
    }
    refuse(
        &mut s,
        "view.set",
        json!({"fov_y_deg": "wide"}),
        &["`fov_y_deg` must be number, got the string \"wide\""],
    );
    refuse(
        &mut s,
        "view.set",
        json!({"fov_deg": 90}),
        &["did you mean `fov_y_deg`"],
    );
    assert_eq!(s.document().view, View::default(), "nothing changed");
}

#[test]
fn inspect_shows_the_view_of_a_world_that_says_nothing_about_it() {
    let mut s = Session::new(gamecraft_world::World::new("Bare", 1));
    let inspect = s.run("world.inspect", &json!({"entities": false})).unwrap();
    assert_eq!(inspect["view"], shown("third_person", true, true));
}

#[test]
fn world_camera_is_editable_and_inspectable_during_play() {
    let mut s = playing();
    let camera = json!({"mode": "fixed", "position": [1.0, 5.0, 10.0], "look_at": [0.0, 0.0, 0.0]});
    let cleared = json!({"camera": null});
    let set = json!({"camera": camera});
    assert_eq!(s.run("camera.get", &json!({})).unwrap(), cleared);
    assert_eq!(s.run("camera.set", &camera).unwrap(), set);
    assert_eq!(s.run("camera.get", &json!({})).unwrap(), set);
    assert_eq!(
        s.run("world.inspect", &json!({"entities": false})).unwrap()["view"]["camera"],
        camera
    );
    assert!(!s.document().to_json().unwrap().contains("\"camera\""));
    assert_eq!(s.run("camera.clear", &json!({})).unwrap(), cleared);
    assert_eq!(s.run("camera.get", &json!({})).unwrap(), cleared);
}

#[test]
fn world_camera_refuses_invalid_fields_atomically() {
    let mut s = example();
    let camera = json!({"mode": "fixed"});
    s.run("camera.set", &camera).unwrap();
    let revision = s.revision();
    for (params, field) in [
        (json!({"mode": "top_down"}), "camera.target"),
        (
            json!({"mode": "follow", "target": "missing"}),
            "camera.target",
        ),
        (json!({"mode": "fixed", "roll_deg": 181}), "camera.roll_deg"),
        (json!({"mode": "fixed", "position": [1, 0]}), "position"),
        (
            json!({"mode": "fixed", "near_m": 2, "far_m": 1}),
            "camera.far_m",
        ),
        (
            json!({"projection": "orthographic", "height_m": 0}),
            "camera.height_m",
        ),
    ] {
        refuse(&mut s, "camera.set", params, &[field]);
    }
    assert_eq!(
        s.run("camera.get", &json!({})).unwrap(),
        json!({"camera": camera})
    );
    assert_eq!(s.revision(), revision);
}

#[test]
fn a_world_camera_says_how_much_look_it_takes() {
    let mut s = playing();
    // Left out, the block says nothing: each mode keeps its default (a player rig turns with
    // the look, a camera the world places does not), and the default mode is not written.
    let set = s
        .run("camera.set", &json!({"mode": "third_person"}))
        .unwrap();
    assert_eq!(set, json!({"camera": {}}));
    // A pack opts a placed camera in, by name; the target is stored as its stable id.
    let set = s
        .run(
            "camera.set",
            &json!({"mode": "follow", "target": "Scout", "turn_with_entity": true, "look": "yaw"}),
        )
        .unwrap();
    assert_eq!(
        set,
        json!({"camera": {"mode": "follow", "target": 3, "turn_with_entity": true, "look": "yaw"}})
    );
    assert_eq!(s.run("camera.get", &json!({})).unwrap(), set);
    // Null is the default again: a layer takes a pack's look off with it.
    let set = s
        .run("camera.set", &json!({"mode": "fixed", "look": null}))
        .unwrap();
    assert_eq!(set, json!({"camera": {"mode": "fixed"}}));
    // A value that is not one of the three, or not a string, is refused by name, and the
    // block stands as it was.
    refuse(
        &mut s,
        "camera.set",
        json!({"mode": "fixed", "look": "mouse"}),
        &[
            "`look` must be one of",
            "\"free\"",
            "\"yaw\"",
            "\"none\"",
            "\"mouse\"",
        ],
    );
    refuse(
        &mut s,
        "camera.set",
        json!({"mode": "fixed", "look": true}),
        &["`look`"],
    );
    assert_eq!(s.run("camera.get", &json!({})).unwrap(), set);
}

#[test]
fn world_camera_tracks_the_stable_target_id_and_can_be_undone() {
    let mut s = example();
    let original = s.document().to_json().unwrap();
    let camera = s
        .run("camera.set", &json!({"mode": "follow", "target": "Scout"}))
        .unwrap();
    assert_eq!(camera["camera"]["target"], 3);
    s.run("entity.set", &json!({"id": 3, "name": "Renamed Scout"}))
        .unwrap();
    let world = s.document();
    let target = world
        .view
        .camera
        .as_ref()
        .unwrap()
        .resolve_target(world)
        .unwrap();
    assert_eq!(target.name, "Renamed Scout");
    s.run("camera.clear", &json!({})).unwrap();
    assert!(s.document().view.camera.is_none());
    s.undo().unwrap();
    assert_eq!(s.run("camera.get", &json!({})).unwrap(), camera);
    s.undo().unwrap();
    s.undo().unwrap();
    assert_eq!(s.document().to_json().unwrap(), original);
}
