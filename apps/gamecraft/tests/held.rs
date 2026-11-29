//! The held weapon of the window, without a GPU: the aim button is an input field the
//! simulation hears; in the first person the weapon moves to the sights over a quarter of a
//! second while the view narrows, and back when the button is let go; a fast look hangs it a
//! little behind and it settles; walking bobs it, running a quarter more, and the camera
//! itself does not move. In the third person none of that is drawn.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them. The window's camera maths is for display only, never for
// a simulation result, so the platform's sines are fine here.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft::game::{Game, Start};
use gamecraft::input::{Controls, Key};
use gamecraft::rig::{FOV_DEG, ViewMode};
use gamecraft_render::held::{AIM_FOV_SHARE, AIM_TIME_S, Held};
use gamecraft_sim::DT;
use gamecraft_world::{Character, Component, EntityDraft, Terrain, TerrainSource, World};
use serde_json::json;

/// A world with one character on flat ground.
fn walker() -> World {
    let mut world = World::new("walk", 1);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world
        .add_entity(EntityDraft {
            name: "Walker".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    world
}

fn first_person() -> Game {
    Game::open(
        walker(),
        &Start {
            view: Some(ViewMode::FirstPerson),
            ..Start::default()
        },
    )
    .unwrap()
}

fn frames(game: &mut Game, count: u32) {
    for _ in 0..count {
        game.frame(DT);
    }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6
}

#[test]
fn the_aim_button_is_an_input_field() {
    let mut c = Controls::new(0.0);
    assert!(!c.record().aiming);
    c.set_aim(true);
    let r = c.record();
    assert!(r.aiming);
    assert_eq!(
        r.params(gamecraft_world::EntityId(7))["aiming"],
        json!(true)
    );
    c.set_aim(false);
    assert!(!c.record().aiming);
    // Let go with every other key (the window lost the focus).
    c.set_aim(true);
    c.release_all();
    assert!(!c.record().aiming);
}

#[test]
fn holding_aim_moves_the_weapon_to_the_sights_and_narrows_the_view() {
    let mut game = first_person();
    assert_eq!(game.view(), ViewMode::FirstPerson);
    assert_eq!(game.held(), Some(Held::HIP));
    assert!(near(game.camera(16.0 / 9.0).fov_y_deg, FOV_DEG));
    game.aim(true);
    frames(&mut game, 1);
    let state = game.session_mut().run("sim.state", &json!({})).unwrap();
    assert_eq!(state["inputs"][0]["aiming"], json!(true));
    // The stated time: a quarter of a second from the hip to the sights.
    frames(&mut game, 6);
    let part = game.held().unwrap().aim;
    assert!(part > 0.1 && part < 0.9, "{part} after 7 frames");
    let narrowed = game.camera(16.0 / 9.0).fov_y_deg;
    assert!(
        narrowed < FOV_DEG && narrowed > FOV_DEG * AIM_FOV_SHARE,
        "{narrowed}"
    );
    frames(&mut game, 9);
    assert!(
        near(game.held().unwrap().aim, 1.0),
        "aimed after {} s: {:?}",
        AIM_TIME_S,
        game.held()
    );
    assert!(
        near(game.camera(16.0 / 9.0).fov_y_deg, FOV_DEG * AIM_FOV_SHARE),
        "{}",
        game.camera(16.0 / 9.0).fov_y_deg
    );
    frames(&mut game, 30);
    assert!(near(game.held().unwrap().aim, 1.0), "it stays while held");
    // Let go: the stated time back, and the view with it.
    game.aim(false);
    frames(&mut game, 1);
    let state = game.session_mut().run("sim.state", &json!({})).unwrap();
    assert_eq!(state["inputs"][0]["aiming"], json!(false));
    frames(&mut game, 15);
    assert!(near(game.held().unwrap().aim, 0.0), "{:?}", game.held());
    assert!(near(game.camera(16.0 / 9.0).fov_y_deg, FOV_DEG));
    // The third person draws no held weapon, and never narrows.
    game.key(Key::ToggleView, true);
    game.key(Key::ToggleView, false);
    assert_eq!(game.view(), ViewMode::ThirdPerson);
    assert_eq!(game.held(), None);
    game.aim(true);
    frames(&mut game, 30);
    assert_eq!(game.held(), None);
    assert!(near(game.camera(16.0 / 9.0).fov_y_deg, FOV_DEG));
}

#[test]
fn a_fast_look_hangs_the_weapon_a_little_behind_and_it_settles() {
    let mut game = first_person();
    frames(&mut game, 5);
    assert_eq!(game.held().unwrap().lag_deg, [0.0, 0.0]);
    // A flick to the right: 40 pixels a frame is 480 degrees a second.
    for _ in 0..3 {
        game.look(40.0, 0.0);
        frames(&mut game, 1);
    }
    let [pitch, yaw] = game.held().unwrap().lag_deg;
    assert!(yaw > 1.0, "hangs to the left of a right turn: {yaw}");
    assert!(yaw <= 5.0, "no further than the cap: {yaw}");
    assert_eq!(pitch, 0.0);
    // Looking up hangs it below.
    for _ in 0..3 {
        game.look(0.0, -40.0);
        frames(&mut game, 1);
    }
    assert!(game.held().unwrap().lag_deg[0] < -1.0);
    // The look stops: the weapon comes back.
    frames(&mut game, 60);
    let lag = game.held().unwrap().lag_deg;
    assert!(lag[0].abs() < 1e-3 && lag[1].abs() < 1e-3, "{lag:?}");
    // The simulation's own aim never lagged: the mouse's look is what it heard, and the
    // body turns with it.
    let state = game.session_mut().run("sim.state", &json!({})).unwrap();
    let facing = game
        .session()
        .current_world()
        .entity(game.player().unwrap())
        .unwrap()
        .rotation_y_deg;
    assert_eq!(state["inputs"][0]["yaw_deg"], json!(facing));
    assert!(
        facing > 300.0,
        "the flick to the right turned the body: {facing}"
    );
}

#[test]
fn walking_bobs_the_weapon_less_when_aimed_and_standing_does_not() {
    let mut game = first_person();
    frames(&mut game, 10);
    assert_eq!(game.held().unwrap().bob_m, [0.0; 2]);
    game.key(Key::Forward, true);
    let (mut hip, mut aimed) = (0.0_f64, 0.0_f64);
    game.aim(true);
    // The first steps: the bob grows with the speed; the aim takes its time.
    for _ in 0..120 {
        game.frame(DT);
        let held = game.held().unwrap();
        let size = held.bob_m[0].hypot(held.bob_m[1]);
        if held.aim < 0.5 {
            hip = hip.max(size);
        } else {
            aimed = aimed.max(size);
        }
    }
    assert!(hip > 0.0, "the hip pose bobs while walking");
    assert!(
        aimed > 0.0 && aimed < hip,
        "less while aimed: {aimed} against {hip}"
    );
    // Standing still: nothing.
    game.key(Key::Forward, false);
    game.key(Key::Back, true);
    game.key(Key::Back, false);
    frames(&mut game, 120);
    assert_eq!(game.held().unwrap().bob_m, [0.0; 2]);
}

/// The widest swing to the side and the highest lift of the weapon's bob, and the highest and
/// the lowest the eye of the view reaches, over two seconds of frames.
fn bob_and_eye(game: &mut Game) -> (f64, f64, [f64; 2]) {
    let (mut swing, mut lift) = (0.0_f64, 0.0_f64);
    let (mut highest, mut lowest) = (f64::MIN, f64::MAX);
    for _ in 0..120 {
        game.frame(DT);
        let held = game.held().expect("the first person holds the weapon");
        swing = swing.max(held.bob_m[0].abs());
        lift = lift.max(held.bob_m[1].abs());
        let y = game.camera(16.0 / 9.0).position[1];
        highest = highest.max(y);
        lowest = lowest.min(y);
    }
    (swing, lift, [highest, lowest])
}

/// Running is a fast walk with a firmer stride: the weapon bobs more than walking, by a
/// quarter at the most, where it swung twice as far and three times as fast before. The
/// camera itself does not bob: the eye stays where it stands while the weapon moves.
#[test]
fn running_bobs_the_weapon_a_little_more_than_walking_and_the_camera_does_not() {
    let mut game = first_person();
    frames(&mut game, 10);
    let standing = game.camera(16.0 / 9.0).position[1];
    game.key(Key::Forward, true);
    let (walk_swing, walk_lift, walk_eye) = bob_and_eye(&mut game);
    assert!(
        walk_swing > 0.0 && walk_lift > walk_swing,
        "walking bobs the weapon: {walk_swing} {walk_lift}"
    );
    assert!(
        near(walk_eye[0], standing) && near(walk_eye[1], standing),
        "the eye stays at its height while walking: {walk_eye:?} against {standing}"
    );
    game.key(Key::Run, true);
    let (run_swing, run_lift, run_eye) = bob_and_eye(&mut game);
    println!("walk {walk_swing} {walk_lift}; run {run_swing} {run_lift}");
    assert!(
        run_swing > walk_swing && run_swing <= walk_swing * 1.25 + 1e-9,
        "running swings a quarter more at the most: {run_swing} against {walk_swing}"
    );
    assert!(
        run_lift > walk_lift && run_lift <= walk_lift * 1.25 + 1e-9,
        "and lifts a quarter more at the most: {run_lift} against {walk_lift}"
    );
    assert!(
        near(run_eye[0], standing) && near(run_eye[1], standing),
        "the eye stays at its height while running: {run_eye:?} against {standing}"
    );
}
