//! The game master's mode of the window, without a GPU: the extension a world turns on with
//! its `view` rule (`game_master`). The keys go through the controls' map and the mouse
//! through the game; every order is the engine's own command, so the journal holds it.
//!
//! - A world without the rule has no mode: F10 does nothing, and nothing of the mode's is
//!   bound.
//! - With the rule: F10 puts the free camera up (and frees the pointer); a click selects a
//!   character and Shift a second; a right-click on the ground sends `gm.order` to both, over
//!   the navigation mesh (`path: "nav"`: the world has terrain).
//! - The list of prefabs, narrowed by a search; a ghost under the cursor; a click spawns it.
//! - Take a character over and play it as the window's own; F10 gives it back (`sim.release`)
//!   and returns to the camera; F10 again resumes the window's own character. The window's own
//!   character keeps the facing it had before, and a character without a behaviour of its own
//!   stands still once it is given back (nothing else would stop its last input).
//! - While the search of the list is typed into, a key is the search's: P does not pause.
//! - The ghost of a prefab stays under the cursor while the camera flies, and the click spawns
//!   it there.
//! - The rule changed over the control channel (`view.set`) is honoured at the next frame.
//!
//! Only with the cargo feature `game-master`.

#![cfg(feature = "game-master")]
// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft::game::{Follows, Game};
use gamecraft::input::Action;
use gamecraft_engine::controls::Input;
use gamecraft_gm::State;
use gamecraft_math::DVec3;
use gamecraft_sim::DT;
use gamecraft_world::{
    Behaviour, Character, Component, EntityDraft, EntityId, Prefab, Shape, Sway, Terrain,
    TerrainSource, View, ViewMode, World,
};

/// A character whose sight line is in a rest (`sway` all zero): the cameras here are the game
/// master's, and a sight line that wanders moves any camera that follows a character.
fn at_rest() -> Character {
    Character {
        sway: Some(Sway {
            stand_mrad: 0.0,
            crouch_mrad: 0.0,
            prone_mrad: 0.0,
            ..Sway::default()
        }),
        ..Character::default()
    }
}
use serde_json::{Value, json};

/// The window the clicks are placed in, pixels.
const SIZE: [f64; 2] = [960.0, 540.0];

/// A world of three characters with a behaviour of their own (so the window's, or the game
/// master's, input takes them over) on flat ground, a fourth without one (nothing takes it
/// over: the input it is given holds until another replaces it), and prefabs to place, as
/// `view` says it is seen.
fn skirmish(view: View) -> World {
    let mut world = World::new("Skirmish", 3);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world.view = view;
    for (name, position) in [
        ("Scout", [0.0, 0.0, 0.0]),
        ("Sentry", [5.0, 0.0, 0.0]),
        ("Rifleman", [10.0, 0.0, 2.0]),
    ] {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position,
                components: vec![
                    Component::Character(at_rest()),
                    Component::Behaviour(Behaviour::default()),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world
        .add_entity(EntityDraft {
            name: "Walker".into(),
            position: [2.0, 0.0, 7.0],
            components: vec![Component::Character(at_rest())],
            ..EntityDraft::default()
        })
        .unwrap();
    world.prefabs.push(Prefab {
        id: "crate".into(),
        name: "Crate".into(),
        components: vec![Component::Shape(Shape::default())],
        children: Vec::new(),
    });
    world.prefabs.push(Prefab {
        id: "barrel".into(),
        name: "Barrel".into(),
        components: vec![Component::Shape(Shape::default())],
        children: Vec::new(),
    });
    world
}

/// A world that turns the game master on.
fn with_game_master() -> World {
    let mut world = skirmish(View::default());
    world.view.game_master = true;
    world
}

/// A game of a world with the game master on, a few frames in.
fn playing() -> Game {
    let mut game = Game::new(with_game_master());
    frames(&mut game, 3);
    game
}

fn frames(game: &mut Game, count: u32) {
    for _ in 0..count {
        game.frame(DT);
    }
}

/// Puts the free camera up (F10) and checks the pointer was freed for it.
fn camera_up(game: &mut Game) {
    let state = game.game_master().unwrap().state();
    assert_eq!(state, State::Playing, "the rule turns the mode on, playing");
    assert_eq!(
        game.input(Input::F10, true),
        Some(Action::Release),
        "the pointer is freed for the mode"
    );
    game.input(Input::F10, false);
    assert_eq!(game.game_master().unwrap().state(), State::Camera);
    assert!(game.pointer_is_free());
    assert_eq!(game.follows(), Follows::GameMaster);
}

/// Puts the camera over the ground, south of the characters and above, looking north-west.
fn overview(game: &mut Game) {
    game.place_free_camera(DVec3::new(8.0, 6.0, 14.0), DVec3::new(5.0, 0.9, 0.0));
    frames(game, 1);
}

/// The pixel `point` of the world is at in the window.
fn pixel(game: &Game, point: DVec3) -> [f64; 2] {
    let aspect = SIZE[0] / SIZE[1];
    gamecraft_gm::pixel(&game.camera(aspect), point, SIZE).expect("the point is in view")
}

/// A button goes down and up at `at`, with a frame between the two clicks of a double one.
fn click(game: &mut Game, button: Input, at: [f64; 2]) {
    game.cursor(at[0], at[1], SIZE[0], SIZE[1]);
    game.input(button, true);
    game.input(button, false);
}

/// A button goes down and up where the world point `point` is in the window.
fn click_at(game: &mut Game, button: Input, point: DVec3) {
    let at = pixel(game, point);
    click(game, button, at);
}

/// A key of the controls goes down and up.
fn press(game: &mut Game, input: Input) {
    game.input(input, true);
    game.input(input, false);
}

/// The catalog's panel alone, of all the screen's panels: the strips and the chips are
/// always in the picture while the free camera is up (2026-12-19), the catalog only while
/// something is placed.
fn catalog(game: &Game) -> Option<gamecraft_render::panel::PanelFrame> {
    let frame = game.gm_panels(960, 540)?;
    let panels: Vec<_> = frame
        .panels
        .iter()
        .filter(|panel| panel.rows.iter().any(|row| row.id.starts_with("prefab:")))
        .cloned()
        .collect();
    (!panels.is_empty()).then_some(gamecraft_render::panel::PanelFrame {
        panels,
        pointer: frame.pointer,
    })
}

/// Where the screen's bottom band starts, pixels from the picture's left edge: its first
/// chip.
fn band_left(game: &Game) -> f64 {
    game.gm_panels(960, 540)
        .expect("the screen")
        .panels
        .iter()
        .flat_map(|panel| panel.rows.iter())
        .filter(|row| row.id.starts_with("chip:"))
        .map(|row| f64::from(row.area.x))
        .fold(f64::MAX, f64::min)
}

/// The commands the journal holds since the game started: (command, params).
fn journal(game: &Game) -> Vec<(String, Value)> {
    game.session()
        .journal()
        .unwrap()
        .entries
        .iter()
        .map(|e| (e.command.clone(), e.params.clone()))
        .collect()
}

/// The last command of the journal that is `command`.
fn last(game: &Game, command: &str) -> Value {
    journal(game)
        .into_iter()
        .filter(|(c, _)| c == command)
        .map(|(_, p)| p)
        .next_back()
        .unwrap_or_else(|| panic!("the journal holds no {command}"))
}

fn character(game: &Game, name: &str) -> EntityId {
    game.session()
        .current_world()
        .entities()
        .find(|e| e.name == name)
        .expect("the character exists")
        .id
}

fn taken_over(game: &Game, id: EntityId) -> bool {
    game.session().live().unwrap().is_taken_over(id)
}

/// Where a character stands in the running world.
fn position(game: &Game, id: EntityId) -> [f64; 3] {
    game.session().current_world().entity(id).unwrap().position
}

/// Where the window's input has a character facing and aiming, (yaw, pitch), as the
/// simulation holds its last input; `None` until it was given one.
fn facing(game: &Game, id: EntityId) -> Option<(f64, f64)> {
    game.session()
        .live()
        .unwrap()
        .input(id)
        .map(|input| (input.yaw_deg, input.pitch_deg))
}

/// Whether two places are the same to within a millimetre on every axis.
fn same_place(a: [f64; 3], b: [f64; 3]) -> bool {
    (0..3).all(|axis| (a[axis] - b[axis]).abs() <= 1e-3)
}

/// The point of the ground under the pixel `at` of the window's picture now (the world's
/// flat ground).
fn ground_under(game: &Game, at: [f64; 2]) -> DVec3 {
    let aspect = SIZE[0] / SIZE[1];
    let ray = gamecraft_gm::ray(&game.camera(aspect), at, SIZE).expect("the camera is valid");
    gamecraft_gm::ground(&ray, game.heights(), 1_000.0).expect("the pixel is over the ground")
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6
}

#[test]
fn a_world_without_the_rule_has_no_game_master() {
    let game = Game::new(skirmish(View::default()));
    assert_eq!(game.game_master().unwrap().state(), State::Off);
    assert!(!game.pointer_is_free());
    assert!(!game.hud_text().contains("Game master"));
    // F10 is bound to nothing there: the camera stays the player's.
    let mut game = game;
    let before = game.camera(16.0 / 9.0);
    assert_eq!(game.input(Input::F10, true), None);
    game.input(Input::F10, false);
    frames(&mut game, 2);
    assert_eq!(game.camera(16.0 / 9.0), before);
    assert_eq!(game.game_master().unwrap().state(), State::Off);
    assert!(matches!(game.follows(), Follows::Character { .. }));
    // Nothing of the mode is bound: the actions exist for every game, bound to nothing.
    let reply = game
        .control(
            r#"{"id": 1, "method": "engine.execute", "params": {"command": "input.actions", "params": {}}}"#,
        )
        .unwrap();
    let reply: Value = serde_json::from_str(&reply).unwrap();
    let toggle = reply["result"]["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == "game_master")
        .expect("the action is listed");
    assert_eq!(toggle["source"], "default");
    assert!(toggle["bindings"].as_array().unwrap().is_empty());
    assert!(!game.title().contains("Game master"));
}

#[test]
fn the_rule_binds_the_keys_of_the_mode_under_the_pack_and_the_user() {
    let mut game = playing();
    let reply = game
        .control(
            r#"{"id": 1, "method": "engine.execute", "params": {"command": "input.actions", "params": {}}}"#,
        )
        .unwrap();
    let reply: Value = serde_json::from_str(&reply).unwrap();
    let actions = reply["result"]["actions"].as_array().unwrap();
    let action = |id: &str| {
        actions
            .iter()
            .find(|a| a["id"] == id)
            .unwrap_or_else(|| panic!("{id}"))
    };
    let toggle = action("game_master");
    assert_eq!(toggle["source"], "mode");
    assert_eq!(toggle["group"], "game_master");
    assert_eq!(toggle["output"], "window");
    assert_eq!(toggle["bindings"][0]["input"], "F10");
    assert_eq!(action("gm_up")["bindings"][0]["input"], "KeyE");
    assert_eq!(action("gm_take_over")["bindings"][0]["input"], "KeyG");
    // The player's own keys are where they were.
    assert_eq!(action("move_forward")["source"], "default");
    assert_eq!(action("toggle_view")["bindings"][0]["input"], "F1");
}

#[test]
fn a_rule_changed_over_the_control_channel_is_honoured_at_the_next_frame() {
    // Off: F10 does nothing.
    let mut game = Game::new(skirmish(View::default()));
    frames(&mut game, 2);
    press(&mut game, Input::F10);
    assert_eq!(game.game_master().unwrap().state(), State::Off);
    // On, by a control line: the next frame binds the mode and it plays.
    game.control(
        r#"{"id": 1, "method": "engine.execute", "params": {"command": "view.set", "params": {"game_master": true}}}"#,
    )
    .unwrap();
    assert_eq!(game.game_master().unwrap().state(), State::Off, "not yet");
    frames(&mut game, 1);
    assert_eq!(game.game_master().unwrap().state(), State::Playing);
    camera_up(&mut game);
    // Off again while the camera is up: the window resumes its own character at once.
    game.control(
        r#"{"id": 2, "method": "engine.execute", "params": {"command": "view.set", "params": {"game_master": false}}}"#,
    )
    .unwrap();
    frames(&mut game, 1);
    assert_eq!(game.game_master().unwrap().state(), State::Off);
    assert!(!game.pointer_is_free());
    assert!(matches!(game.follows(), Follows::Character { .. }));
    assert_eq!(
        game.input(Input::KeyH, true),
        None,
        "the mode's keys went with it"
    );
}

#[test]
fn f10_puts_the_free_camera_up_and_back() {
    let mut game = playing();
    let before = game.camera(16.0 / 9.0);
    camera_up(&mut game);
    // The camera starts where the window looked, so nothing jumps.
    let camera = game.camera(16.0 / 9.0);
    for axis in 0..3 {
        assert!(
            near(camera.position[axis], before.position[axis]),
            "{camera:?} from {before:?}"
        );
    }
    assert!(game.title().contains("Game master"));
    assert!(game.hud_text().starts_with("Game master · free camera"));
    assert!(game.hud_text().contains("W A S D fly"));
    // The window's own character stands parked: nothing of the keys reaches it.
    let scout = character(&game, "Scout");
    let walk = |game: &Game| {
        game.session()
            .current_world()
            .entity(scout)
            .unwrap()
            .position
    };
    game.input(Input::KeyW, true);
    frames(&mut game, 10);
    game.input(Input::KeyW, false);
    assert_eq!(walk(&game), [0.0, 0.0, 0.0], "the player does not walk");
    // W flew the camera along its heading instead, and the eye stays over the ground.
    let flown = game.game_master().unwrap().free_camera().position();
    assert!(flown.y >= 2.0 - 1e-9, "{flown}");
    assert!(
        (flown.x - camera.position[0]).hypot(flown.z - camera.position[2]) > 1.0,
        "{flown}"
    );
    // A right drag looks: the yaw turns; the player's view does not.
    let facing = |game: &Game| game.display_world().entity(scout).unwrap().rotation_y_deg;
    let player_yaw = facing(&game);
    let camera_yaw = game.game_master().unwrap().free_camera().yaw_deg();
    game.input(Input::MouseRight, true);
    game.cursor(480.0, 270.0, SIZE[0], SIZE[1]);
    game.cursor(380.0, 270.0, SIZE[0], SIZE[1]);
    assert!(
        game.pointer_confined(),
        "the window keeps the cursor in while looking"
    );
    game.input(Input::MouseRight, false);
    assert!(!game.pointer_confined());
    assert_ne!(
        game.game_master().unwrap().free_camera().yaw_deg(),
        camera_yaw,
        "the free camera turned"
    );
    assert_eq!(facing(&game), player_yaw, "the player's view did not turn");
    // F10 again: back to the window's own character, and its keys are the player's again.
    assert_eq!(game.input(Input::F10, true), None);
    game.input(Input::F10, false);
    assert_eq!(game.game_master().unwrap().state(), State::Playing);
    assert!(!game.pointer_is_free());
    assert!(matches!(game.follows(), Follows::Character { id, .. } if id == scout));
    assert!(!game.title().contains("Game master"));
    game.input(Input::KeyW, true);
    frames(&mut game, 10);
    game.input(Input::KeyW, false);
    assert_ne!(walk(&game), [0.0, 0.0, 0.0], "the player walks again");
}

#[test]
fn a_click_selects_shift_adds_and_a_box_takes_several() {
    let mut game = playing();
    camera_up(&mut game);
    overview(&mut game);
    assert!(game.hud_text().contains("free camera"));
    // Click Sentry: it is the selection, and the panel describes it.
    click_at(&mut game, Input::MouseLeft, DVec3::new(5.0, 0.9, 0.0));
    let (scout, sentry, rifleman) = (
        character(&game, "Scout"),
        character(&game, "Sentry"),
        character(&game, "Rifleman"),
    );
    assert_eq!(
        game.game_master().unwrap().selection().as_slice(),
        &[sentry]
    );
    assert!(game.hud_text().contains("Selected 1: `Sentry`"));
    // A plain click replaces: Scout alone.
    click_at(&mut game, Input::MouseLeft, DVec3::new(0.0, 0.9, 0.0));
    assert_eq!(game.game_master().unwrap().selection().as_slice(), &[scout]);
    // Shift and a click adds: Scout and Sentry, in the order chosen.
    game.input(Input::ShiftLeft, true);
    click_at(&mut game, Input::MouseLeft, DVec3::new(5.0, 0.9, 0.0));
    game.input(Input::ShiftLeft, false);
    assert_eq!(
        game.game_master().unwrap().selection().as_slice(),
        &[scout, sentry]
    );
    assert!(game.hud_text().contains("Selected 2: `Scout`, `Sentry`"));
    // What the mode draws: a ring round each of the two, of overlay lines.
    let markers = game.gm_markers(game.session().current_world());
    assert_eq!(markers.len(), 2 * 16, "two rings of 16 segments");
    // A box round the three takes them all (Shift keeps the two and adds the third).
    let a = pixel(&game, DVec3::new(-1.0, 2.5, 0.0));
    let b = pixel(&game, DVec3::new(11.0, -0.5, 2.0));
    game.input(Input::ShiftLeft, true);
    game.cursor(a[0], a[1], SIZE[0], SIZE[1]);
    game.input(Input::MouseLeft, true);
    game.cursor(b[0], b[1], SIZE[0], SIZE[1]);
    game.input(Input::MouseLeft, false);
    game.input(Input::ShiftLeft, false);
    assert_eq!(
        game.game_master().unwrap().selection().as_slice(),
        &[scout, sentry, rifleman]
    );
    assert_eq!(
        game.gm_markers(game.session().current_world()).len(),
        3 * 16
    );
    // A click on the sky empties it; Shift and the same keeps it. Under the top strip of
    // the screen (2026-12-19), which takes the clicks on it: the sky is below it.
    click(&mut game, Input::MouseLeft, [480.0, 40.0]);
    assert!(game.game_master().unwrap().selection().is_empty());
    assert_eq!(game.gm_markers(game.session().current_world()).len(), 0);
}

#[test]
fn a_right_click_on_the_ground_orders_the_selection_over_the_navigation_mesh() {
    let mut game = playing();
    camera_up(&mut game);
    overview(&mut game);
    // Nothing selected: the right-click says so and sends nothing.
    click_at(&mut game, Input::MouseRight, DVec3::new(5.0, 0.0, 6.0));
    assert!(
        game.take_notices()
            .iter()
            .any(|l| l.contains("select characters to send")),
        "told to select first"
    );
    assert!(!journal(&game).iter().any(|(c, _)| c == "gm.order"));
    // Two selected: one command orders both, over the mesh (the world has ground).
    let (scout, sentry) = (character(&game, "Scout"), character(&game, "Sentry"));
    click_at(&mut game, Input::MouseLeft, DVec3::new(0.0, 0.9, 0.0));
    game.input(Input::ShiftLeft, true);
    click_at(&mut game, Input::MouseLeft, DVec3::new(5.0, 0.9, 0.0));
    game.input(Input::ShiftLeft, false);
    click_at(&mut game, Input::MouseRight, DVec3::new(5.0, 0.0, 6.0));
    let order = last(&game, "gm.order");
    assert_eq!(order["entity"], json!([scout.0, sentry.0]));
    assert_eq!(order["order"], "move");
    assert_eq!(order["point"], json!([5.0, 6.0]));
    assert_eq!(order["path"], "nav");
    assert!(order.get("formation").is_none());
    assert!(
        game.take_notices()
            .iter()
            .any(|l| l.contains("gm.order, move of 2 character(s)")),
        "told what became of it"
    );
    // The panel shows the order from gm.overview once it is read again (once a second).
    frames(&mut game, 70);
    let hud = game.hud_text();
    assert!(hud.contains("Sentry") && hud.contains("order"), "{hud}");
    // A right drag is no order: it looks.
    let before = journal(&game).len();
    game.cursor(480.0, 270.0, SIZE[0], SIZE[1]);
    game.input(Input::MouseRight, true);
    game.cursor(300.0, 270.0, SIZE[0], SIZE[1]);
    game.input(Input::MouseRight, false);
    assert_eq!(journal(&game).len(), before);
}

#[test]
fn the_keys_give_hold_a_formation_and_a_patrol() {
    let mut game = playing();
    camera_up(&mut game);
    overview(&mut game);
    let (scout, sentry) = (character(&game, "Scout"), character(&game, "Sentry"));
    game.input(Input::ShiftLeft, true);
    click_at(&mut game, Input::MouseLeft, DVec3::new(0.0, 0.9, 0.0));
    click_at(&mut game, Input::MouseLeft, DVec3::new(5.0, 0.9, 0.0));
    game.input(Input::ShiftLeft, false);
    // H: both hold where they stand.
    press(&mut game, Input::KeyH);
    let hold = last(&game, "gm.order");
    assert_eq!(hold["entity"], json!([scout.0, sentry.0]));
    assert_eq!(hold["order"], "hold");
    assert_eq!(hold["path"], "nav");
    // F cycles the formation: the next order is a line, then a wedge, a column, none.
    for said in ["line", "wedge", "column"] {
        press(&mut game, Input::KeyF);
        click_at(&mut game, Input::MouseRight, DVec3::new(5.0, 0.0, 6.0));
        let order = last(&game, "gm.order");
        assert_eq!(order["formation"], said);
        assert_eq!(order["entity"], json!([scout.0, sentry.0]));
    }
    press(&mut game, Input::KeyF);
    click_at(&mut game, Input::MouseRight, DVec3::new(5.0, 0.0, 6.0));
    assert!(last(&game, "gm.order").get("formation").is_none());
    // T: a patrol of two points clicked on the ground, sent with Enter (or T again).
    press(&mut game, Input::KeyT);
    assert!(game.hud_text().contains("Patrol: click the points"));
    click_at(&mut game, Input::MouseLeft, DVec3::new(5.0, 0.0, 6.0));
    click_at(&mut game, Input::MouseLeft, DVec3::new(-3.0, 0.0, 6.0));
    // Each point is ringed, and joined to the one before.
    assert_eq!(
        game.gm_markers(game.session().current_world()).len(),
        4 * 16 + 1
    );
    press(&mut game, Input::Enter);
    let patrol = last(&game, "gm.order");
    assert_eq!(patrol["order"], "patrol");
    assert_eq!(patrol["route"], json!([[5.0, 6.0], [-3.0, 6.0]]));
    assert_eq!(patrol["path"], "nav");
    assert_eq!(
        game.gm_markers(game.session().current_world()).len(),
        2 * 16
    );
    // Esc calls a patrol being placed off, and sends nothing.
    let before = journal(&game).len();
    press(&mut game, Input::KeyT);
    click_at(&mut game, Input::MouseLeft, DVec3::new(5.0, 0.0, 6.0));
    press(&mut game, Input::Escape);
    assert!(!game.hud_text().contains("Patrol:"));
    assert_eq!(journal(&game).len(), before);
}

#[test]
fn delete_removes_the_selection() {
    let mut game = playing();
    camera_up(&mut game);
    overview(&mut game);
    let lamp = game
        .session_mut()
        .run(
            "entity.add",
            &json!({"name": "Lamp", "position": [7.0, 0.0, -3.0], "components": [{"type": "shape", "kind": "box"}]}),
        )
        .unwrap();
    let lamp = EntityId(lamp["id"].as_u64().unwrap());
    frames(&mut game, 1);
    click_at(&mut game, Input::MouseLeft, DVec3::new(7.0, 0.5, -3.0));
    assert_eq!(game.game_master().unwrap().selection().as_slice(), &[lamp]);
    press(&mut game, Input::Delete);
    assert!(game.session().current_world().entity(lamp).is_none());
    assert!(last(&game, "entity.remove_many")["ids"] == json!([lamp.0]));
    assert!(game.game_master().unwrap().selection().is_empty());
    // Nothing selected: nothing goes.
    let before = journal(&game).len();
    press(&mut game, Input::Delete);
    assert_eq!(journal(&game).len(), before);
}

#[test]
fn the_list_of_prefabs_narrows_and_a_ghost_is_spawned_where_it_is_clicked() {
    let mut game = playing();
    camera_up(&mut game);
    overview(&mut game);
    // Tab: the list, every prefab of the world.
    press(&mut game, Input::Tab);
    assert!(game.game_master().unwrap().is_typing());
    assert!(game.hud_text().contains("Prefabs, 2 of 2"));
    assert!(
        game.hud_text().contains("> crate (Crate)")
            && game.hud_text().contains("  barrel (Barrel)")
    );
    // Typed characters narrow it; the flight's keys do nothing meanwhile.
    game.text("ba");
    assert!(game.hud_text().contains("Prefabs, 1 of 2"));
    assert!(
        game.hud_text().contains("> barrel (Barrel)") && !game.hud_text().contains("crate (Crate)")
    );
    game.text("\u{8}");
    assert!(
        game.hud_text().contains("Prefabs, 1 of 2"),
        "a control character types nothing"
    );
    // Backspace erases: `b` matches the barrel only, nothing matches both again.
    press(&mut game, Input::Backspace);
    assert!(
        game.hud_text().contains("Prefabs, 1 of 2")
            && game.hud_text().contains("> barrel (Barrel)")
    );
    press(&mut game, Input::Backspace);
    assert!(game.hud_text().contains("Prefabs, 2 of 2"));
    // The arrows choose, the wheel too.
    press(&mut game, Input::ArrowDown);
    assert!(game.hud_text().contains("> barrel (Barrel)"));
    game.wheel(true);
    assert!(game.hud_text().contains("> crate (Crate)"));
    // Enter: the crate is chosen and its ghost follows the cursor; nothing is spawned yet.
    // The catalog is a panel of the picture while the list is open.
    let panel = catalog(&game).expect("the catalog's panel");
    assert!(panel.row("prefab:crate").is_some() && panel.row("prefab:barrel").is_some());
    press(&mut game, Input::Enter);
    assert!(!game.game_master().unwrap().is_typing());
    assert!(game.hud_text().contains("placing crate"));
    let at = pixel(&game, DVec3::new(8.0, 0.0, 3.0));
    game.cursor(at[0], at[1], SIZE[0], SIZE[1]);
    // The ghost (card 5, 2026-12-18): the rectangle of the crate's footprint with its front
    // third bold, and an arrowhead on the ground; no post, the height is in the card at the
    // cursor. So: the front side as three lines, one line for each of the other three sides,
    // and the arrowhead's five lines as three each, all flat on the ground.
    let markers = game.gm_markers(game.session().current_world());
    assert_eq!(markers.len(), 3 + 3 + 5 * 3, "{markers:?}");
    let ground = markers[0].from[1];
    assert!(
        markers
            .iter()
            .all(|t| t.from[1] == ground && t.to[1] == ground),
        "no post: every line of the ghost lies on the ground: {markers:?}"
    );
    assert!(
        game.session()
            .current_world()
            .prefab_instances("crate")
            .is_empty()
    );
    // R turns it by a quarter; the click spawns it, turned, with its base on the ground.
    press(&mut game, Input::KeyR);
    click(&mut game, Input::MouseLeft, at);
    let spawned = last(&game, "prefab.spawn");
    assert_eq!(spawned["prefab"], "crate");
    assert_eq!(spawned["at"], json!([8.0, 3.0]));
    assert_eq!(spawned["rotation_y_deg"], 90.0);
    let placed = game.session().current_world().prefab_instances("crate");
    assert_eq!(placed.len(), 1);
    assert_eq!(
        game.session()
            .current_world()
            .entity(placed[0])
            .unwrap()
            .position,
        [8.0, 0.0, 3.0]
    );
    // A plain click ends the placing (Shift and a click keeps the ghost for the next one,
    // since 2026-12-16; `gamecraft-gm`'s own tests place a row that way).
    assert!(!game.hud_text().contains("placing"));
    assert!(catalog(&game).is_none());
    // Tab again lists what stands now.
    press(&mut game, Input::Tab);
    assert!(game.hud_text().contains("crate (Crate) x1"));
}

#[test]
fn the_panel_of_words_stands_to_the_right_of_the_catalog() {
    // Both are at the left of the picture on their own: the screen's bottom band and the
    // catalog's panel (each built 2026-12-16). While the catalog is shown the band starts to
    // the right of it; merged, they overprinted each other first (2026-12-18).
    let mut game = playing();
    camera_up(&mut game);
    overview(&mut game);
    assert!(catalog(&game).is_none());
    let at_the_left = band_left(&game);
    assert!(
        at_the_left < 20.0,
        "{at_the_left} px from the left, the catalog away"
    );
    // Tab: the catalog.
    press(&mut game, Input::Tab);
    let shown = catalog(&game).expect("the catalog's panel");
    let right = shown
        .panels
        .iter()
        .map(|panel| f64::from(panel.area.x + panel.area.w))
        .fold(0.0, f64::max);
    let beside = band_left(&game);
    assert!(
        beside > right,
        "the band starts at {beside} px, the catalog ends at {right} px"
    );
    // Tab again: the catalog is away, and the band is back where it was.
    press(&mut game, Input::Tab);
    assert!(catalog(&game).is_none());
    assert_eq!(band_left(&game), at_the_left);
}

#[test]
fn a_character_is_taken_over_played_and_given_back() {
    let mut game = playing();
    camera_up(&mut game);
    overview(&mut game);
    // Nobody selected: G says what to do.
    press(&mut game, Input::KeyG);
    assert!(
        game.take_notices()
            .iter()
            .any(|l| l.contains("select a character to take over")),
        "told to select one"
    );
    let (scout, sentry) = (character(&game, "Scout"), character(&game, "Sentry"));
    click_at(&mut game, Input::MouseLeft, DVec3::new(5.0, 0.9, 0.0));
    press(&mut game, Input::KeyG);
    assert_eq!(
        game.game_master().unwrap().state(),
        State::TakenOver(sentry)
    );
    assert_eq!(
        game.player(),
        Some(sentry),
        "the window plays it as its own"
    );
    assert_eq!(game.view(), gamecraft::rig::ViewMode::ThirdPerson);
    assert!(
        matches!(game.follows(), Follows::Character { id, view: ViewMode::ThirdPerson, .. } if id == sentry)
    );
    frames(&mut game, 2);
    assert!(taken_over(&game, sentry));
    assert!(!taken_over(&game, scout));
    assert!(game.title().contains("playing Sentry"));
    assert!(!game.pointer_is_free(), "the pointer is the player's again");
    // Its keys walk it, as the window's own character.
    let start = game
        .session()
        .current_world()
        .entity(sentry)
        .unwrap()
        .position;
    game.input(Input::KeyW, true);
    frames(&mut game, 15);
    game.input(Input::KeyW, false);
    let walked = game
        .session()
        .current_world()
        .entity(sentry)
        .unwrap()
        .position;
    assert_ne!(walked, start, "{walked:?}");
    // G gives it back to its behaviour and the camera returns behind it.
    press(&mut game, Input::KeyG);
    assert!(!taken_over(&game, sentry));
    assert!(
        journal(&game)
            .iter()
            .any(|(c, p)| c == "sim.release" && p["entity"] == sentry.0)
    );
    assert_eq!(game.game_master().unwrap().state(), State::Camera);
    assert_eq!(game.follows(), Follows::GameMaster);
    // Nobody is driven from the camera: the window's own character is its player again.
    assert_eq!(game.player(), Some(scout));
    assert!(game.session().live().unwrap().body(scout).is_some());
    // Take the window's own character over: F10 gives it back and resumes the window's play.
    click_at(&mut game, Input::MouseLeft, DVec3::new(0.0, 0.9, 0.0));
    press(&mut game, Input::KeyG);
    assert_eq!(game.game_master().unwrap().state(), State::TakenOver(scout));
    assert_eq!(game.input(Input::F10, true), None);
    game.input(Input::F10, false);
    assert_eq!(game.game_master().unwrap().state(), State::Playing);
    assert_eq!(game.player(), Some(scout));
}

#[test]
fn the_keys_are_the_controls_to_rebind() {
    // A user who binds the switch elsewhere has it there: F10 then does nothing.
    let mut game = playing();
    game.control(
        r#"{"id": 1, "method": "engine.execute", "params": {"command": "input.bind", "params": {"action": "game_master", "binding": "F8", "replace": true}}}"#,
    )
    .unwrap();
    frames(&mut game, 1);
    assert_eq!(game.input(Input::F10, true), None);
    game.input(Input::F10, false);
    assert_eq!(game.game_master().unwrap().state(), State::Playing);
    assert_eq!(game.input(Input::F8, true), Some(Action::Release));
    game.input(Input::F8, false);
    assert_eq!(game.game_master().unwrap().state(), State::Camera);
}

#[test]
fn a_restart_forgets_the_camera_and_the_character_taken_over() {
    let mut game = playing();
    camera_up(&mut game);
    overview(&mut game);
    click_at(&mut game, Input::MouseLeft, DVec3::new(5.0, 0.9, 0.0));
    let sentry = character(&game, "Sentry");
    press(&mut game, Input::KeyG);
    assert_eq!(game.player(), Some(sentry));
    // F6: playing the window's own character again, the selection gone.
    press(&mut game, Input::F6);
    assert_eq!(game.game_master().unwrap().state(), State::Playing);
    assert!(!game.game_master().unwrap().selection().contains(sentry));
    assert!(
        !taken_over(&game, sentry),
        "the new simulation knows no take-over"
    );
}

#[test]
fn a_character_without_a_behaviour_stands_still_once_it_is_given_back() {
    let mut game = playing();
    camera_up(&mut game);
    overview(&mut game);
    let walker = character(&game, "Walker");
    assert!(
        game.session()
            .current_world()
            .entity(walker)
            .unwrap()
            .behaviour()
            .is_none()
    );
    click_at(&mut game, Input::MouseLeft, DVec3::new(2.0, 0.9, 7.0));
    assert_eq!(
        game.game_master().unwrap().selection().as_slice(),
        &[walker]
    );
    press(&mut game, Input::KeyG);
    assert_eq!(
        game.player(),
        Some(walker),
        "it is played as the window's own"
    );
    // Holding W walks it; with no behaviour to take over from, it is not marked taken over.
    let start = position(&game, walker);
    game.input(Input::KeyW, true);
    frames(&mut game, 15);
    assert!(!taken_over(&game, walker));
    assert!(!same_place(position(&game, walker), start), "it walks");
    // G while W is still held gives it back: it stands still from then on, also once W is
    // let go (a character without a behaviour keeps its last input unless it is given one).
    press(&mut game, Input::KeyG);
    assert_eq!(game.game_master().unwrap().state(), State::Camera);
    assert!(last(&game, "sim.release")["entity"] == walker.0);
    frames(&mut game, 10);
    let given_back = position(&game, walker);
    game.input(Input::KeyW, false);
    frames(&mut game, 60);
    assert!(
        same_place(position(&game, walker), given_back),
        "a character given back stands where it was: {:?} then {:?}",
        given_back,
        position(&game, walker)
    );
    // The same by F10 from a take-over: released, and the window resumes its own.
    overview(&mut game);
    click_at(
        &mut game,
        Input::MouseLeft,
        DVec3::new(given_back[0], given_back[1] + 0.9, given_back[2]),
    );
    assert_eq!(
        game.game_master().unwrap().selection().as_slice(),
        &[walker]
    );
    press(&mut game, Input::KeyG);
    assert_eq!(game.player(), Some(walker));
    game.input(Input::KeyW, true);
    frames(&mut game, 15);
    assert!(!same_place(position(&game, walker), given_back), "it walks");
    assert_eq!(game.input(Input::F10, true), None);
    game.input(Input::F10, false);
    assert_eq!(game.game_master().unwrap().state(), State::Playing);
    frames(&mut game, 10);
    let given_back = position(&game, walker);
    game.input(Input::KeyW, false);
    frames(&mut game, 60);
    assert!(
        same_place(position(&game, walker), given_back),
        "given back by F10 it stands still too: {:?} then {:?}",
        given_back,
        position(&game, walker)
    );
}

#[test]
fn the_own_character_keeps_its_facing_when_another_is_taken_over_and_given_back() {
    let mut world = with_game_master();
    // Two characters face where nobody else does.
    for (name, degrees) in [("Sentry", 90.0), ("Rifleman", 200.0)] {
        let id = world.entities().find(|e| e.name == name).unwrap().id;
        world.entity_mut(id).unwrap().rotation_y_deg = degrees;
    }
    let mut game = Game::new(world);
    frames(&mut game, 3);
    let (scout, sentry, rifleman) = (
        character(&game, "Scout"),
        character(&game, "Sentry"),
        character(&game, "Rifleman"),
    );
    // The window's own character looks aside and a little up.
    game.look(-60.0, -30.0);
    frames(&mut game, 2);
    let own = facing(&game, scout).expect("the window's own character got its input");
    assert!(own.0 > 0.0 && own.1 > 0.0, "turned aside and up: {own:?}");
    camera_up(&mut game);
    overview(&mut game);
    // G: Sentry is played from where it faces, level where the window looked.
    click_at(&mut game, Input::MouseLeft, DVec3::new(5.0, 0.9, 0.0));
    press(&mut game, Input::KeyG);
    frames(&mut game, 2);
    assert_eq!(facing(&game, sentry), Some((90.0, own.1)));
    // Given back with G: the window's own character faces where it did before. (In the camera
    // it stands parked, looking level; its aim comes back with the window's play below.)
    press(&mut game, Input::KeyG);
    frames(&mut game, 2);
    assert_eq!(
        facing(&game, scout).map(|f| f.0),
        Some(own.0),
        "the take-over turned the window's own character"
    );
    // The same by F10 from a take-over of another character.
    overview(&mut game);
    click_at(&mut game, Input::MouseLeft, DVec3::new(10.0, 0.9, 2.0));
    press(&mut game, Input::KeyG);
    frames(&mut game, 2);
    assert_eq!(facing(&game, rifleman), Some((200.0, own.1)));
    assert_eq!(game.input(Input::F10, true), None);
    game.input(Input::F10, false);
    assert_eq!(game.game_master().unwrap().state(), State::Playing);
    frames(&mut game, 2);
    assert_eq!(
        facing(&game, scout),
        Some(own),
        "F10 from a take-over did not turn the window's own character"
    );
}

#[test]
fn a_key_typed_into_the_search_is_not_a_window_action() {
    let mut game = playing();
    camera_up(&mut game);
    let view = game.view();
    press(&mut game, Input::Tab);
    assert!(game.game_master().unwrap().is_typing());
    // P goes into the search (nothing matches it) and does not pause; F1, F5 and F6 wait too.
    game.text("p");
    assert_eq!(game.input(Input::KeyP, true), None);
    game.input(Input::KeyP, false);
    assert!(!game.is_paused(), "P was typed into the search");
    assert!(
        game.hud_text().contains("nothing matches"),
        "{}",
        game.hud_text()
    );
    press(&mut game, Input::F1);
    assert_eq!(game.view(), view, "F1 was typed, not pressed");
    press(&mut game, Input::F5);
    press(&mut game, Input::F6);
    assert!(
        !game
            .take_notices()
            .iter()
            .any(|l| l == "Restarted" || l.starts_with("Saved")),
        "F5 and F6 were typed, not pressed"
    );
    // Esc ends the typing (it releases the pointer as well): the list closes.
    assert_eq!(game.input(Input::Escape, true), Some(Action::Release));
    game.input(Input::Escape, false);
    assert!(!game.game_master().unwrap().is_typing());
    // Outside the search the window's keys act again.
    press(&mut game, Input::KeyP);
    assert!(game.is_paused());
}

#[test]
fn the_ghost_stays_under_the_cursor_while_the_camera_flies_and_is_spawned_there() {
    let mut game = playing();
    camera_up(&mut game);
    overview(&mut game);
    press(&mut game, Input::Tab);
    press(&mut game, Input::Enter);
    assert!(game.hud_text().contains("placing crate"));
    // The cursor over the ground, east of the characters.
    let at = pixel(&game, DVec3::new(8.0, 0.0, 3.0));
    game.cursor(at[0], at[1], SIZE[0], SIZE[1]);
    let before = ground_under(&game, at);
    assert!(same_place(before.to_array(), [8.0, 0.0, 3.0]));
    // The camera flies on while the cursor stays where it is: the ground under the cursor is
    // another point now, and the ghost is drawn there.
    game.input(Input::KeyW, true);
    frames(&mut game, 15);
    game.input(Input::KeyW, false);
    frames(&mut game, 1);
    let now = ground_under(&game, at);
    assert!(
        (now.x - before.x).hypot(now.z - before.z) > 1.0,
        "the camera flew: {before:?} then {now:?}"
    );
    let markers = game.gm_markers(game.session().current_world());
    assert!(
        markers
            .iter()
            .all(|t| (t.from[0] - now.x).hypot(t.from[2] - now.z) <= 1.0
                && (t.to[0] - now.x).hypot(t.to[2] - now.z) <= 1.0),
        "the ghost is drawn under the cursor: {markers:?}"
    );
    // A click without the cursor moving spawns the prefab under the cursor.
    game.input(Input::MouseLeft, true);
    game.input(Input::MouseLeft, false);
    let spawned = last(&game, "prefab.spawn");
    let [x, z] = [
        spawned["at"][0].as_f64().unwrap(),
        spawned["at"][1].as_f64().unwrap(),
    ];
    assert!(
        (x - now.x).abs() <= 0.006 && (z - now.z).abs() <= 0.006,
        "spawned at ({x}, {z}), the cursor is over {now:?}"
    );
}
