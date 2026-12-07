//! The view a project's `world.json` says (`view`): read, merged by a mod, written back only
//! where it is not the default, and refused naming the file.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{apply, load_one, pack, pack_of, packs, village};
use gamecraft_project::Project;
use gamecraft_world::{VIEW_FOV_DEFAULT_DEG, View, ViewMode};
use serde_json::json;

/// A realism-first game's rule: through the character's eyes only, no crosshair.
fn strict() -> View {
    View {
        start: ViewMode::FirstPerson,
        third_person: false,
        crosshair: false,
        game_master: false,
        hud_profiles: Vec::new(),
        camera: None,
        fov_y_deg: VIEW_FOV_DEFAULT_DEG,
        turn_based: false,
    }
}

#[test]
fn a_world_json_says_how_the_world_is_seen_and_an_unchanged_save_writes_nothing() {
    let mut world = village();
    world.view = strict();
    let (mut project, saving) = Project::create("game", "Game", "village", &world).unwrap();
    let source = pack_of("game", &saving.plan);
    project.finish_save(saving);
    let text = &source.files["worlds/village/world.json"];
    let fields: serde_json::Value = serde_json::from_str(text).unwrap();
    assert_eq!(
        fields["view"],
        json!({"crosshair": false, "start": "first_person", "third_person": false}),
        "nested keys are sorted, as everywhere in a world.json: {text}"
    );
    let (project, loaded) = load_one("game", &source);
    assert_eq!(loaded.view, strict());
    assert!(project.plan_save(&loaded).unwrap().plan.is_empty());
}

#[test]
fn a_project_saying_nothing_about_the_view_keeps_its_files() {
    let world = village();
    assert_eq!(world.view, View::default());
    let (mut project, saving) = Project::create("game", "Game", "village", &world).unwrap();
    let source = pack_of("game", &saving.plan);
    project.finish_save(saving);
    let text = &source.files["worlds/village/world.json"];
    assert!(!text.contains("view"), "{text}");
    let (project, loaded) = load_one("game", &source);
    assert_eq!(loaded.view, View::default());
    assert!(project.plan_save(&loaded).unwrap().plan.is_empty());
    // A hand-written world.json: no view, and nothing written back.
    let tiny = pack(
        "tiny",
        &[
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "tiny", "worlds": ["w"]}"#,
            ),
            (
                "worlds/w/world.json",
                r#"{"gamecraft_world": 1, "seed": 4}"#,
            ),
        ],
    );
    let (project, world) = load_one("tiny", &tiny);
    assert_eq!(world.view, View::default());
    assert!(project.plan_save(&world).unwrap().plan.is_empty());
}

#[test]
fn a_mod_changes_the_view_with_the_keys_it_names() {
    let mut world = village();
    world.view = View {
        start: ViewMode::FirstPerson,
        third_person: false,
        crosshair: true,
        game_master: false,
        hud_profiles: Vec::new(),
        camera: None,
        fov_y_deg: VIEW_FOV_DEFAULT_DEG,
        turn_based: false,
    };
    let (mut project, saving) = Project::create("game", "Game", "village", &world).unwrap();
    let game = pack_of("game", &saving.plan);
    project.finish_save(saving);
    let mut mod_pack = pack(
        "mod",
        &[
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "mod", "depends": [{"id": "game"}]}"#,
            ),
            (
                "worlds/village/world.json",
                r#"{"gamecraft_world": 1, "view": {"crosshair": false}}"#,
            ),
        ],
    );
    let all = packs(vec![("game", game.clone()), ("mod", mod_pack.clone())]);
    let (project, mut loaded) = Project::load("mod", &all, None).unwrap();
    assert_eq!(loaded.view, strict(), "the mod's keys over the game's");
    assert!(project.plan_save(&loaded).unwrap().plan.is_empty());
    // A change in the session that opens the mod is a patch of the mod's own file: what it
    // now says, and the game's keys it undoes.
    loaded.view.third_person = true;
    loaded.view.start = ViewMode::ThirdPerson;
    let saving = project.plan_save(&loaded).unwrap();
    assert_eq!(
        saving.plan.writes.len(),
        1,
        "{:?}",
        saving.plan.writes.keys()
    );
    let text = &saving.plan.writes["worlds/village/world.json"];
    let patch: serde_json::Value = serde_json::from_str(text).unwrap();
    assert_eq!(
        patch["view"],
        json!({"crosshair": false, "start": null, "third_person": null}),
        "{text}"
    );
    apply(&mut mod_pack, &saving.plan);
    let all = packs(vec![("game", game), ("mod", mod_pack)]);
    let (_, reloaded) = Project::load("mod", &all, None).unwrap();
    assert_eq!(
        reloaded.view,
        View {
            crosshair: false,
            game_master: false,
            hud_profiles: Vec::new(),
            ..View::default()
        }
    );
}

#[test]
fn a_bad_view_in_a_world_json_is_refused_naming_the_file() {
    let cases: [(&str, &[&str]); 7] = [
        (
            r#"{"start": "second"}"#,
            &["view.start must be `first_person` or `third_person`, got \"second\""],
        ),
        (r#"{"start": 1}"#, &["view.start must be a string"]),
        (
            r#"{"thrird_person": false}"#,
            &["unknown field `thrird_person`", "`third_person`"],
        ),
        (r#""first_person""#, &["`view`", "it must be an object"]),
        (
            r#"{"crosshair": "no"}"#,
            &["view.crosshair must be `true` or `false`"],
        ),
        (
            r#"{"fov_y_deg": 200}"#,
            &["view.fov_y_deg is 200; it must be from 30 to 120 degrees"],
        ),
        (
            r#"{"fov_y_deg": "wide"}"#,
            &["view.fov_y_deg must be a number from 30 to 120 degrees, got \"wide\""],
        ),
    ];
    for (view, needles) in cases {
        let world_json = format!(r#"{{"gamecraft_world": 1, "view": {view}}}"#);
        let files = [
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "tiny", "worlds": ["w"]}"#,
            ),
            ("worlds/w/world.json", world_json.as_str()),
        ];
        let source = pack("tiny", &files);
        let e = Project::load("tiny", &packs(vec![("tiny", source)]), None)
            .err()
            .unwrap_or_else(|| panic!("{world_json} should be refused"));
        let e = e.to_string();
        assert!(e.contains("worlds/w/world.json"), "{e}");
        for needle in needles {
            assert!(e.contains(needle), "`{e}` lacks `{needle}`");
        }
    }
}

#[test]
fn a_mod_sets_the_field_of_view_with_its_key_and_the_game_keeps_theirs() {
    let mut world = village();
    world.view = strict();
    world.view.fov_y_deg = 80.0;
    let (mut project, saving) = Project::create("game", "Game", "village", &world).unwrap();
    let game = pack_of("game", &saving.plan);
    project.finish_save(saving);
    let text = &game.files["worlds/village/world.json"];
    let fields: serde_json::Value = serde_json::from_str(text).unwrap();
    assert_eq!(
        fields["view"],
        json!({
            "crosshair": false,
            "fov_y_deg": 80.0,
            "start": "first_person",
            "third_person": false,
        }),
        "nested keys are sorted, as everywhere in a world.json: {text}"
    );
    let (project, loaded) = load_one("game", &game);
    assert_eq!(loaded.view, world.view);
    assert!(project.plan_save(&loaded).unwrap().plan.is_empty());
    // A mod changes that one key; the game's others stay, and a save of the mod writes its
    // key and nothing of the game's.
    let mod_pack = pack(
        "mod",
        &[
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "mod", "depends": [{"id": "game"}]}"#,
            ),
            (
                "worlds/village/world.json",
                r#"{"gamecraft_world": 1, "view": {"fov_y_deg": 100}}"#,
            ),
        ],
    );
    let all = packs(vec![("game", game), ("mod", mod_pack)]);
    let (project, loaded) = Project::load("mod", &all, None).unwrap();
    assert_eq!(
        loaded.view,
        View {
            fov_y_deg: 100.0,
            ..strict()
        }
    );
    assert!(project.plan_save(&loaded).unwrap().plan.is_empty());
    // A world that sets the default says nothing about it in its file.
    let mut world = village();
    world.view.fov_y_deg = VIEW_FOV_DEFAULT_DEG;
    let (mut project, saving) = Project::create("plain", "Plain", "village", &world).unwrap();
    let plain = pack_of("plain", &saving.plan);
    project.finish_save(saving);
    assert!(!plain.files["worlds/village/world.json"].contains("fov_y_deg"));
}

#[test]
fn a_world_that_forbids_the_third_person_yet_starts_in_it_is_refused() {
    // The rule is one of the world the packs give together, not of one file: a mod may
    // forbid the third person over a game that starts in the first, and is fine.
    let world_json =
        r#"{"gamecraft_world": 1, "view": {"start": "third_person", "third_person": false}}"#;
    let files = [
        (
            "pack.json",
            r#"{"gamecraft_pack": 1, "id": "tiny", "worlds": ["w"]}"#,
        ),
        ("worlds/w/world.json", world_json),
    ];
    let e = Project::load("tiny", &packs(vec![("tiny", pack("tiny", &files))]), None)
        .err()
        .unwrap_or_else(|| panic!("{world_json} should be refused"));
    let e = e.to_string();
    assert!(
        e.contains("the world `w`") && e.contains("view.start is third person"),
        "{e}"
    );
    assert!(
        e.contains("`first_person` while `view.third_person` is false"),
        "{e}"
    );
    // The same two keys, each from the pack that may say it: the mod forbids the third person
    // over a game that starts in the first person.
    let mut world = village();
    world.view.start = ViewMode::FirstPerson;
    let (mut project, saving) = Project::create("game", "Game", "village", &world).unwrap();
    let game = pack_of("game", &saving.plan);
    project.finish_save(saving);
    let half = pack(
        "half",
        &[
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "half", "depends": [{"id": "game"}]}"#,
            ),
            (
                "worlds/village/world.json",
                r#"{"gamecraft_world": 1, "view": {"third_person": false}}"#,
            ),
        ],
    );
    let all = packs(vec![("game", game), ("half", half)]);
    let (_, world) = Project::load("half", &all, None).unwrap();
    assert_eq!(
        world.view,
        View {
            start: ViewMode::FirstPerson,
            third_person: false,
            crosshair: true,
            game_master: false,
            hud_profiles: Vec::new(),
            camera: None,
            fov_y_deg: VIEW_FOV_DEFAULT_DEG,
            turn_based: false,
        }
    );
}

#[test]
fn the_world_camera_survives_a_project_save_and_can_be_cleared_by_a_pack() {
    let source = pack(
        "game",
        &[
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "game", "worlds": ["w"]}"#,
            ),
            (
                "worlds/w/world.json",
                r#"{"gamecraft_world": 1, "view": {"camera": {"mode": "fixed", "projection": "orthographic", "height_m": 12}}}"#,
            ),
        ],
    );
    let (project, loaded) = load_one("game", &source);
    assert_eq!(loaded.view.camera.as_ref().unwrap().height_m(), 12.0);
    assert!(project.plan_save(&loaded).unwrap().plan.is_empty());
    let patch = pack(
        "mod",
        &[
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "mod", "depends": [{"id": "game"}]}"#,
            ),
            ("worlds/w/world.json", r#"{"gamecraft_world": 1}"#),
        ],
    );
    let all = packs(vec![("game", source.clone()), ("mod", patch.clone())]);
    let (project, mut world) = Project::load("mod", &all, None).unwrap();
    let mut patch = patch;
    world.view.camera.as_mut().unwrap().height_m = Some(8.0);
    let saving = project.plan_save(&world).unwrap();
    apply(&mut patch, &saving.plan);
    let all = packs(vec![("game", source.clone()), ("mod", patch.clone())]);
    let (project, mut world) = Project::load("mod", &all, None).unwrap();
    assert_eq!(world.view.camera.as_ref().unwrap().height_m(), 8.0);

    world.view.camera = None;
    let saving = project.plan_save(&world).unwrap();
    apply(&mut patch, &saving.plan);
    let all = packs(vec![("game", source), ("mod", patch)]);
    let (_, reloaded) = Project::load("mod", &all, None).unwrap();
    assert!(reloaded.view.camera.is_none());
}
