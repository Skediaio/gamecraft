//! How a world is seen when it is played (`view`): the file format, the defaults and the rule.

use super::{EXAMPLE_PRETTY, example_world, full_world};
use crate::view::VIEW_FOV_DEFAULT_DEG;
use crate::{View, ViewMode, World};

/// The example document with a `view` field (a `"view": {...}` line) where the format writes
/// it: after the environment.
fn with_view(view: &str) -> String {
    let at = "  \"next_entity_id\": 3,";
    assert!(EXAMPLE_PRETTY.contains(at));
    let view = view.trim();
    assert!(
        view.starts_with("\"view\"") && !view.ends_with(','),
        "{view}"
    );
    EXAMPLE_PRETTY.replacen(at, &format!("  {view},\n{at}"), 1)
}

#[test]
fn a_world_saying_nothing_about_the_view_keeps_its_text() {
    let world = example_world();
    assert_eq!(world.view, View::default());
    assert_eq!(world.view.start, ViewMode::ThirdPerson);
    assert!(world.view.third_person && world.view.crosshair);
    let text = world.to_json().unwrap();
    assert_eq!(text, EXAMPLE_PRETTY, "the text is the one it always was");
    assert!(
        !text.contains("view"),
        "nothing is written for the defaults"
    );
    // The state hash is a hash of this text (with the characters stilled): the same text,
    // the same hash.
    assert_eq!(World::from_json(&text).unwrap(), world);
}

#[test]
fn the_view_is_written_only_where_it_is_not_the_default_and_reads_back() {
    let mut world = full_world();
    world.view.start = ViewMode::FirstPerson;
    let text = world.to_json().unwrap();
    assert!(
        text.contains("\"view\": {\n    \"start\": \"first_person\"\n  },"),
        "only what differs from the default is written: {text}"
    );
    assert!(!text.contains("\"third_person\"") && !text.contains("\"crosshair\""));
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, world);
    assert_eq!(back.view, View::starting(ViewMode::FirstPerson));

    let strict = View {
        start: ViewMode::FirstPerson,
        third_person: false,
        crosshair: false,
        game_master: false,
        hud_profiles: Vec::new(),
        camera: None,
        fov_y_deg: VIEW_FOV_DEFAULT_DEG,
        turn_based: false,
    };
    world.view = strict.clone();
    let text = world.to_json().unwrap();
    assert!(
        text.contains(
            "\"view\": {\n    \"start\": \"first_person\",\n    \"third_person\": false,\n    \
             \"crosshair\": false\n  },"
        ),
        "{text}"
    );
    let back = World::from_json(&text).unwrap();
    assert_eq!(back.view, strict);

    // Back to the default by a file: nothing is written again.
    let back = World::from_json(&with_view("  \"view\": {\"third_person\": true}")).unwrap();
    assert_eq!(back.view, View::default());
    assert_eq!(back.to_json().unwrap(), EXAMPLE_PRETTY);
    // The game master is an extension a game turns on: off unless a file says so, and then
    // the only key written.
    let sandbox = World::from_json(&with_view("  \"view\": {\"game_master\": true}")).unwrap();
    assert!(sandbox.view.game_master);
    assert_eq!(
        sandbox.view,
        View {
            game_master: true,
            hud_profiles: Vec::new(),
            ..View::default()
        }
    );
    let text = sandbox.to_json().unwrap();
    assert!(
        text.contains("\"view\": {\n    \"game_master\": true\n  },"),
        "{text}"
    );
    assert_eq!(World::from_json(&text).unwrap(), sandbox);
}

#[test]
fn a_world_is_played_in_turns_only_where_its_view_says_so() {
    // Off unless a file says so; then the only key written, read back the same.
    let mut world = full_world();
    assert!(!world.view.turn_based && world.view.is_default());
    let board = World::from_json(&with_view("  \"view\": {\"turn_based\": true}")).unwrap();
    assert!(board.view.turn_based);
    assert_eq!(
        board.view,
        View {
            turn_based: true,
            ..View::default()
        }
    );
    assert!(!board.view.is_default());
    let text = board.to_json().unwrap();
    assert!(
        text.contains("\"view\": {\n    \"turn_based\": true\n  },"),
        "{text}"
    );
    assert_eq!(World::from_json(&text).unwrap(), board);
    // Back to the default by a file, or by a merge patch's null: written by nothing again.
    for view in [
        "  \"view\": {\"turn_based\": false}",
        "  \"view\": {\"turn_based\": null}",
    ] {
        let back = World::from_json(&with_view(view)).unwrap();
        assert!(!back.view.turn_based, "{view}");
        assert_eq!(back.to_json().unwrap(), EXAMPLE_PRETTY, "{view}");
    }
    // Through the API too, and beside the other keys in the order of the file's view.
    world.view.turn_based = true;
    world.view.start = ViewMode::FirstPerson;
    assert!(world.validate().is_ok());
    let text = world.to_json().unwrap();
    assert!(
        text.contains(
            "\"view\": {\n    \"start\": \"first_person\",\n    \"turn_based\": true\n  },"
        ),
        "{text}"
    );
    assert_eq!(World::from_json(&text).unwrap().view, world.view);
    // Not a switch: refused, naming the field.
    let e = World::from_json(&with_view("  \"view\": {\"turn_based\": \"yes\"}"))
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("view.turn_based must be `true` or `false`"),
        "{e}"
    );
    assert_eq!(
        View::read(&serde_json::json!({"turn_based": 1})).unwrap_err(),
        "view.turn_based must be `true` or `false`, got 1"
    );
    assert_eq!(
        View::read(&serde_json::json!({"turn_based": true})).unwrap(),
        View {
            turn_based: true,
            ..View::default()
        }
    );
}

#[test]
fn a_view_in_a_file_takes_the_defaults_for_what_it_leaves_out() {
    let world = World::from_json(&with_view("  \"view\": {\"crosshair\": false}")).unwrap();
    assert_eq!(
        world.view,
        View {
            crosshair: false,
            ..View::default()
        }
    );
    assert_eq!(world.view.start, ViewMode::ThirdPerson);
}

#[test]
fn a_bad_view_is_refused_naming_the_field_and_what_is_allowed() {
    let read = |view: &str| World::from_json(&with_view(view)).unwrap_err().to_string();
    let e = read("  \"view\": {\"start\": \"second\"}");
    assert!(
        e.contains("view.start must be `first_person` or `third_person`, got \"second\""),
        "{e}"
    );
    let e = read("  \"view\": {\"start\": 1}");
    assert!(e.contains("view.start must be a string"), "{e}");
    let e = read("  \"view\": {\"thrird_person\": false}");
    assert!(
        e.contains("unknown field `thrird_person`")
            && e.contains(
                "the keys are `start`, `third_person`, `crosshair`, `game_master`, `hud_profiles`, `fov_y_deg`, `camera` and `turn_based`"
            ),
        "{e}"
    );
    let e = read("  \"view\": \"first_person\"");
    assert!(e.contains("it must be an object"), "{e}");
    let e = read("  \"view\": {\"crosshair\": \"no\"}");
    assert!(
        e.contains("view.crosshair must be `true` or `false`"),
        "{e}"
    );
    let e = read("  \"view\": {\"game_master\": \"no\"}");
    assert!(
        e.contains("view.game_master must be `true` or `false`"),
        "{e}"
    );
    // A `.gamecraft` file also says where.
    let text = with_view("  \"view\": {\"start\": \"second\"}");
    let line = text.lines().position(|l| l.contains("\"view\"")).unwrap() + 1;
    let e = World::from_json(&text).unwrap_err().to_string();
    assert!(e.contains(&format!("line {line}")), "{e}");
    // The rule, checked by the world: a world that forbids the third person does not start
    // in it. The error names the field and the way out.
    let e = read("  \"view\": {\"start\": \"third_person\", \"third_person\": false}");
    assert!(
        e.contains(
            "view.start is third person; it must be `first_person` while \
                    `view.third_person` is false"
        ),
        "{e}"
    );
    // The same world built through the API, and one whose start is allowed.
    let mut world = full_world();
    world.view.third_person = false;
    let e = world.validate().unwrap_err().to_string();
    assert!(e.contains("view.start is third person"), "{e}");
    assert!(
        world.to_json().is_err(),
        "an invalid world is never written"
    );
    world.view.start = ViewMode::FirstPerson;
    assert!(world.validate().is_ok());
    assert!(world.to_json().is_ok());
    world.view.crosshair = false;
    assert!(world.validate().is_ok());
    // The reader itself does not check the rule (the world does), and takes a plain object.
    let strict =
        View::read(&serde_json::json!({"start": "first_person", "third_person": false})).unwrap();
    assert_eq!(
        strict,
        View {
            start: ViewMode::FirstPerson,
            third_person: false,
            ..View::default()
        }
    );
    assert_eq!(View::read(&serde_json::json!({})).unwrap(), View::default());
    assert!(
        View::read(&serde_json::json!({"start": "third_person", "third_person": false})).is_ok()
    );
    // A null is how a merge patch removes a key a pack below set: the default again.
    assert_eq!(
        View::read(&serde_json::json!({"start": null, "crosshair": false})).unwrap(),
        View {
            crosshair: false,
            ..View::default()
        }
    );
}

#[test]
fn the_field_of_view_is_written_only_where_it_is_not_the_default_and_reads_back() {
    // A world that says nothing keeps the field of view every window showed, and writes it.
    let mut world = full_world();
    assert_eq!(world.view.fov_y_deg, 70.0);
    assert!(world.view.fov_is_default());
    assert!(!world.to_json().unwrap().contains("fov_y_deg"));
    // Both bounds are a world's to set; each is written alone, and reads back.
    for degrees in [30.0, 90.5, 120.0] {
        world.view.fov_y_deg = degrees;
        let text = world.to_json().unwrap();
        assert!(
            text.contains(&format!(
                "\"view\": {{\n    \"fov_y_deg\": {degrees:?}\n  }}"
            )),
            "{degrees}: {text}"
        );
        let back = World::from_json(&text).unwrap();
        assert_eq!(back.view, world.view);
        assert_eq!(
            back.view,
            View {
                fov_y_deg: degrees,
                ..View::default()
            }
        );
        assert!(!back.view.fov_is_default());
        assert!(!back.view.is_default());
    }
    // Beside other keys, in the order of the file's view; and back to the default, written by
    // nothing again (a null is how a merge patch removes a key a pack below set).
    let text = with_view("  \"view\": {\"start\": \"first_person\", \"fov_y_deg\": 95}");
    let world = World::from_json(&text).unwrap();
    assert_eq!(world.view.fov_y_deg, 95.0);
    assert_eq!(world.view.start, ViewMode::FirstPerson);
    let out = world.to_json().unwrap();
    assert!(
        out.contains(
            "\"view\": {\n    \"start\": \"first_person\",\n    \"fov_y_deg\": 95.0\n  },"
        ),
        "{out}"
    );
    assert_eq!(World::from_json(&out).unwrap(), world);
    let back = World::from_json(&with_view(
        "  \"view\": {\"fov_y_deg\": 70, \"crosshair\": null}",
    ))
    .unwrap();
    assert_eq!(back.view, View::default());
    assert_eq!(back.to_json().unwrap(), EXAMPLE_PRETTY);
}

#[test]
fn a_bad_field_of_view_is_refused_naming_the_field_and_the_range() {
    let read = |view: &str| World::from_json(&with_view(view)).unwrap_err().to_string();
    for (bad, said) in [
        ("200", "200"),
        ("29.5", "29.5"),
        ("-70", "-70"),
        ("1e9", "1000000000"),
    ] {
        let e = read(&format!("  \"view\": {{\"fov_y_deg\": {bad}}}"));
        assert!(
            e.contains(&format!(
                "view.fov_y_deg is {said}; it must be from 30 to 120 degrees"
            )),
            "{bad}: {e}"
        );
    }
    for (bad, said) in [("\"wide\"", "\"wide\""), ("true", "true"), ("[90]", "[90]")] {
        let e = read(&format!("  \"view\": {{\"fov_y_deg\": {bad}}}"));
        assert!(
            e.contains(&format!(
                "view.fov_y_deg must be a number from 30 to 120 degrees, got {said}"
            )),
            "{bad}: {e}"
        );
    }
    // A `.gamecraft` file also says where.
    let text = with_view("  \"view\": {\"fov_y_deg\": 200}");
    let line = text.lines().position(|l| l.contains("\"view\"")).unwrap() + 1;
    let e = World::from_json(&text).unwrap_err().to_string();
    assert!(e.contains(&format!("line {line}")), "{e}");
    // The same world built through the API is refused by its validation, so never written; a
    // number that is not one too.
    let mut world = full_world();
    for bad in [200.0, 29.0, f64::NAN, f64::INFINITY] {
        world.view.fov_y_deg = bad;
        let e = world.validate().unwrap_err().to_string();
        assert!(
            e.contains("view.fov_y_deg")
                && e.contains("it must be a finite number from 30 to 120 degrees"),
            "{bad}: {e}"
        );
        assert!(world.to_json().is_err(), "{bad}");
    }
    world.view.fov_y_deg = 30.0;
    assert!(world.validate().is_ok());
    assert!(world.to_json().is_ok());
    // The reader checks the range too, with the same sentence, for a pack's `world.json`.
    assert_eq!(
        View::read(&serde_json::json!({"fov_y_deg": 200})).unwrap_err(),
        "view.fov_y_deg is 200; it must be from 30 to 120 degrees"
    );
}

#[test]
fn a_view_shows_the_first_person_always_and_the_third_only_when_allowed() {
    let free = View::default();
    assert!(free.allows(ViewMode::FirstPerson) && free.allows(ViewMode::ThirdPerson));
    let strict = View::starting(ViewMode::FirstPerson);
    assert!(strict.allows(ViewMode::FirstPerson) && strict.allows(ViewMode::ThirdPerson));
    let mut strict = strict;
    strict.third_person = false;
    assert!(strict.allows(ViewMode::FirstPerson));
    assert!(!strict.allows(ViewMode::ThirdPerson));
    assert!(View::default().is_default());
    assert!(!strict.is_default());
}

#[test]
fn a_view_is_read_as_a_command_line_spells_it_and_named_in_a_sentence() {
    for (text, mode) in [
        ("first", ViewMode::FirstPerson),
        ("first_person", ViewMode::FirstPerson),
        (" third ", ViewMode::ThirdPerson),
        ("third_person", ViewMode::ThirdPerson),
    ] {
        assert_eq!(ViewMode::parse(text), Some(mode), "{text}");
    }
    for bad in ["", "second", "FIRST", "first-person", "3rd"] {
        assert_eq!(ViewMode::parse(bad), None, "{bad}");
    }
    assert_eq!(ViewMode::FirstPerson.short_name(), "first");
    assert_eq!(ViewMode::ThirdPerson.short_name(), "third");
    assert_eq!(ViewMode::FirstPerson.to_string(), "first person");
    assert_eq!(ViewMode::ThirdPerson.to_string(), "third person");
    assert_eq!(ViewMode::FirstPerson.toggled(), ViewMode::ThirdPerson);
    assert_eq!(ViewMode::ThirdPerson.toggled(), ViewMode::FirstPerson);
}

#[test]
fn a_world_camera_round_trips_with_only_the_written_fields() {
    let camera = r#""view": {"camera": {"mode": "top_down", "projection": "orthographic", "height_m": 12.0, "target": "1"}}"#;
    let world = World::from_json(&with_view(camera)).unwrap();
    let written = world.to_json().unwrap();
    let root: serde_json::Value = serde_json::from_str(&written).unwrap();
    assert_eq!(
        root["view"]["camera"],
        serde_json::json!({"mode": "top_down", "projection": "orthographic", "height_m": 12.0, "target": "1"})
    );
    assert_eq!(World::from_json(&written).unwrap(), world);
    let absent = World::from_json(&with_view(r#""view": {"camera": null}"#)).unwrap();
    assert_eq!(absent.to_json().unwrap(), EXAMPLE_PRETTY);
}

#[test]
fn a_world_camera_names_invalid_fields() {
    for (camera, field) in [
        (r#"{"mode": "free"}"#, "camera.mode"),
        (r#"{"mode": "follow"}"#, "camera.target"),
        (
            r#"{"mode": "fixed", "position": [0,5,10], "look_at": [0,5,10]}"#,
            "camera.look_at",
        ),
        (
            r#"{"projection": "orthographic", "height_m": "wide"}"#,
            "camera.height_m",
        ),
    ] {
        let doc = with_view(&format!(r#""view": {{"camera": {camera}}}"#));
        let error = World::from_json(&doc).unwrap_err().to_string();
        assert!(error.contains(field), "{error}");
    }
}

#[test]
fn a_camera_says_how_much_look_it_takes_and_the_file_round_trips_it() {
    use serde_json::{Value, json};

    // The docs' example (`design/camera.md`, *Look*): a chase camera whose heading the mouse
    // turns, written only with what it supplied and read back the same.
    let doc = r#""view": {"camera": {"mode": "follow", "target": "1", "turn_with_entity": true, "look": "yaw"}}"#;
    let world = World::from_json(&with_view(doc)).unwrap();
    let written = world.to_json().unwrap();
    let root: serde_json::Value = serde_json::from_str(&written).unwrap();
    assert_eq!(
        root["view"]["camera"],
        json!({"mode": "follow", "target": "1", "turn_with_entity": true, "look": "yaw"})
    );
    assert_eq!(World::from_json(&written).unwrap(), world);
    // A pack opts a camera the world places in, and a player rig out.
    let placed = crate::WorldCamera::read(&json!({"mode": "fixed", "look": "free"})).unwrap();
    assert_eq!(
        serde_json::to_value(&placed).unwrap()["look"],
        json!("free")
    );
    let rig = crate::WorldCamera::read(&json!({"mode": "first_person", "look": "none"})).unwrap();
    assert_eq!(serde_json::to_value(&rig).unwrap()["look"], json!("none"));
    // Left out, nothing is written: each mode keeps its default; a layer takes a pack's look
    // off with null.
    for block in [
        json!({"mode": "third_person"}),
        json!({"mode": "fixed"}),
        json!({"mode": "fixed", "look": null}),
    ] {
        let camera = crate::WorldCamera::read(&block).unwrap();
        assert!(
            serde_json::to_value(&camera).unwrap().get("look").is_none(),
            "{block}"
        );
    }
    // The default of each mode: a player camera takes every look, a camera the world places
    // none; what a file says goes over it.
    use crate::CameraLook;
    let takes = |block: &Value| crate::WorldCamera::read(block).unwrap().look();
    for mode in ["first_person", "third_person"] {
        assert_eq!(takes(&json!({"mode": mode})), CameraLook::Free, "{mode}");
    }
    for mode in ["fixed", "follow", "top_down"] {
        let mut block = json!({"mode": mode});
        if mode != "fixed" {
            block["target"] = json!(1);
        }
        assert_eq!(takes(&block), CameraLook::None, "{mode}");
        block["look"] = json!("yaw");
        assert_eq!(takes(&block), CameraLook::Yaw, "{mode}: opted in");
    }
    assert_eq!(
        takes(&json!({"mode": "first_person", "look": "none"})),
        CameraLook::None
    );
    assert_eq!(
        (
            CameraLook::None.name(),
            CameraLook::Yaw.name(),
            CameraLook::Free.name()
        ),
        ("none", "yaw", "free")
    );
    assert!(
        !CameraLook::None.takes_yaw()
            && !CameraLook::None.takes_pitch()
            && CameraLook::Yaw.takes_yaw()
            && !CameraLook::Yaw.takes_pitch()
            && CameraLook::Free.takes_yaw()
            && CameraLook::Free.takes_pitch()
    );
    // A value that is not one of the three is refused, naming the field and the ones there are.
    let e = World::from_json(&with_view(r#""view": {"camera": {"look": "mouse"}}"#))
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("camera.look")
            && e.contains("`none`")
            && e.contains("`yaw`")
            && e.contains("`free`"),
        "{e}"
    );
}

#[test]
fn a_numeric_world_camera_target_does_not_fall_back_to_an_entity_name() {
    use crate::{EntityDraft, EntityId, WorldCamera};
    use serde_json::json;

    let mut world = example_world();
    let target = world
        .add_entity(EntityDraft {
            name: "1".into(),
            ..EntityDraft::default()
        })
        .unwrap();
    let by_id = WorldCamera::read(&json!({"mode": "follow", "target": 1})).unwrap();
    let by_reference = WorldCamera::read(&json!({"mode": "follow", "target": "1"})).unwrap();
    assert_eq!(by_id.resolve_target(&world).unwrap().id, EntityId(1));
    assert_eq!(by_reference.resolve_target(&world).unwrap().id, EntityId(1));
    world.remove_entity(EntityId(1)).unwrap();
    assert!(by_id.resolve_target(&world).is_none());
    assert_eq!(by_reference.resolve_target(&world).unwrap().id, target);
}
