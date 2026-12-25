//! The held weapon of the window, without a GPU: a click of the aim button is an input field
//! the simulation hears; in the first person the weapon moves to the sights over a quarter of
//! a second while the view narrows, and back at a second click; holding the button past a
//! click focuses the view (it narrows further, the aim is not toggled); a fast look hangs the
//! weapon a little behind and it settles; walking bobs it, running a quarter more, and the
//! camera itself does not move. In the third person none of that is drawn.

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
use gamecraft_render::held::{AIM_FOV_SHARE, AIM_TIME_S, FOCUS_EASE_S, Held};
use gamecraft_sim::DT;
use gamecraft_world::attachments::Attachment;
use gamecraft_world::held::{FOCUS_STEADY_MAX, FOCUS_ZOOM_DEFAULT, Focus};
use gamecraft_world::{
    Character, Component, EntityDraft, Launcher, Model, Terrain, TerrainSource, World,
};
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
    first_person_of(walker())
}

/// A game of `world` in the first person.
fn first_person_of(world: World) -> Game {
    Game::open(
        world,
        &Start {
            view: Some(ViewMode::FirstPerson),
            menu: false,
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

/// A click of the aim button: pressed and let go within the click's time.
fn click_aim(game: &mut Game) {
    game.aim(true);
    game.aim(false);
}

#[test]
fn the_aim_button_is_an_input_field_toggled_by_a_click() {
    let mut c = Controls::new(0.0);
    assert!(!c.record().aiming);
    // The press alone is nothing: the aim toggles on the release of a short press.
    c.set_aim(true);
    let r = c.record();
    assert!(!r.aiming);
    assert_eq!(
        r.params(gamecraft_world::EntityId(7))["aiming"],
        json!(false)
    );
    c.set_aim(false);
    let r = c.record();
    assert!(r.aiming);
    assert_eq!(
        r.params(gamecraft_world::EntityId(7))["aiming"],
        json!(true)
    );
    c.set_aim(true);
    c.set_aim(false);
    assert!(!c.record().aiming, "a second click: off");
    // Let go with every other key (the window lost the focus).
    c.set_aim(true);
    c.set_aim(false);
    assert!(c.record().aiming);
    c.release_all();
    assert!(!c.record().aiming);
}

#[test]
fn a_click_of_aim_moves_the_weapon_to_the_sights_and_narrows_the_view() {
    let mut game = first_person();
    assert_eq!(game.view(), ViewMode::FirstPerson);
    assert_eq!(game.held(), Some(Held::HIP));
    assert!(near(game.camera(16.0 / 9.0).fov_y_deg, FOV_DEG));
    click_aim(&mut game);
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
    assert!(near(game.held().unwrap().aim, 1.0), "it stays aimed");
    // A second click: the stated time back, and the view with it.
    click_aim(&mut game);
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
    click_aim(&mut game);
    frames(&mut game, 30);
    assert_eq!(game.held(), None);
    assert!(near(game.camera(16.0 / 9.0).fov_y_deg, FOV_DEG));
    assert!(
        game.session_mut().run("sim.state", &json!({})).unwrap()["inputs"][0]["aiming"]
            == json!(true),
        "the simulation hears the aim in the third person too"
    );
}

/// Frames until `on` is true, and how many that took.
fn frames_until(game: &mut Game, on: impl Fn(&Game) -> bool) -> u32 {
    let mut count = 0;
    while !on(game) {
        game.frame(DT);
        count += 1;
        assert!(count < 1000, "never");
    }
    count
}

/// Holding the aim button past a click focuses the view: nothing happens on the press or
/// before the hold's time, then over a fifth of a second the field of view narrows to the
/// default share of what is carried (nothing here), and it comes back when the button is let
/// go; the aim is never toggled, and the simulation hears none of it. Aimed by a click, the
/// focus narrows the sight picture further: the base times the aim's share times the focus's.
#[test]
fn holding_the_aim_button_focuses_the_view_and_never_toggles_the_aim() {
    let mut game = first_person();
    frames(&mut game, 5);
    assert!(!game.focusing() && !aiming(&mut game));
    game.aim(true);
    frames(&mut game, 1);
    assert!(
        !game.focusing() && !aiming(&mut game),
        "the press alone does nothing"
    );
    let held = frames_until(&mut game, |g| g.focusing());
    assert!(
        (11..=13).contains(&held),
        "{held} frames to the hold's time (200 ms)"
    );
    assert_eq!(game.focus(), 0.0, "nothing at the instant it turns on");
    assert!(!aiming(&mut game), "a hold never toggles the aim");
    assert!(near(game.camera(16.0 / 9.0).fov_y_deg, FOV_DEG));
    // Half the ease: half the narrowing; the whole at its end.
    frames(&mut game, 6);
    assert!(near(game.focus(), 0.5), "{}", game.focus());
    let half = game.camera(16.0 / 9.0).fov_y_deg;
    let want = FOV_DEG * (1.0 - (1.0 - FOCUS_ZOOM_DEFAULT) * 0.5);
    assert!(near(half, want), "{half} against {want}");
    frames(&mut game, 6);
    assert!(near(game.focus(), 1.0), "{}", game.focus());
    let focused = game.camera(16.0 / 9.0).fov_y_deg;
    assert!(near(focused, FOV_DEG * FOCUS_ZOOM_DEFAULT), "{focused}");
    frames(&mut game, 30);
    assert!(near(game.focus(), 1.0), "held on, it stays");
    assert!(!aiming(&mut game));
    assert_eq!(game.held().unwrap().aim, 0.0, "at the hip all along");
    // Let go: the frame that sees the release starts the way back from where it is (nothing
    // moves at that instant), then back over the same time, and the view with it.
    game.aim(false);
    frames(&mut game, 1);
    assert!(
        near(game.focus(), 1.0),
        "nothing at the instant of the release"
    );
    frames(&mut game, 6);
    assert!(near(game.focus(), 0.5), "{}", game.focus());
    frames(&mut game, 6);
    assert!(near(game.focus(), 0.0), "{}", game.focus());
    assert!(!game.focusing());
    assert!(near(game.camera(16.0 / 9.0).fov_y_deg, FOV_DEG));
    assert!(!aiming(&mut game), "the release of a hold is no click");
    // Aimed by a click, then a hold: the sight picture narrows further, 70 x 0.88 x 0.67,
    // and the aim stands when the button is let go.
    click_aim(&mut game);
    frames(&mut game, 20);
    assert!(aiming(&mut game) && near(game.held().unwrap().aim, 1.0));
    assert!(near(
        game.camera(16.0 / 9.0).fov_y_deg,
        FOV_DEG * AIM_FOV_SHARE
    ));
    game.aim(true);
    frames_until(&mut game, |g| g.focusing());
    frames(&mut game, 13);
    assert!(near(game.focus(), 1.0), "{}", game.focus());
    let both = game.camera(16.0 / 9.0).fov_y_deg;
    assert!(
        near(both, FOV_DEG * AIM_FOV_SHARE * FOCUS_ZOOM_DEFAULT),
        "{both}"
    );
    game.aim(false);
    frames(&mut game, 13);
    assert!(near(game.focus(), 0.0));
    assert!(aiming(&mut game), "the click's aim stands");
    assert!(near(
        game.camera(16.0 / 9.0).fov_y_deg,
        FOV_DEG * AIM_FOV_SHARE
    ));
    // In the third person the view never narrows, focused or not.
    game.key(Key::ToggleView, true);
    game.key(Key::ToggleView, false);
    game.aim(true);
    frames_until(&mut game, |g| g.focusing());
    frames(&mut game, 13);
    assert!(near(game.focus(), 1.0));
    assert!(near(game.camera(16.0 / 9.0).fov_y_deg, FOV_DEG));
    game.aim(false);
    // The time of the ease is the stated one.
    assert_eq!(FOCUS_EASE_S, 0.2);
    assert_eq!(Focus::default().steady, FOCUS_STEADY_MAX);
}

/// Whether the simulation hears the player aiming.
fn aiming(game: &mut Game) -> bool {
    game.session_mut().run("sim.state", &json!({})).unwrap()["inputs"][0]["aiming"] == json!(true)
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
    click_aim(&mut game);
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

/// [`walker`] whose character carries a launcher and a soldier's model with a sight on its
/// `rifle` socket that declares `aim_zoom` (`docs/design/attachments.md`, *What an attachment
/// changes about its weapon*).
fn walker_zooming(aim_zoom: f64) -> World {
    let mut world = walker();
    let walker = world.find("Walker").unwrap();
    let mut model = Model::of("models/soldier.glb");
    model.attachments.push(Attachment {
        aim_zoom: Some(aim_zoom),
        ..Attachment::new("rifle", "models/sight.glb")
    });
    let entity = world.entity_mut(walker).unwrap();
    entity.set_component(Component::Launcher(Launcher::default()));
    entity.set_component(Component::Model(model));
    world
}

/// Aimed by a click, and the frames that settle the aim.
fn aimed(game: &mut Game) {
    click_aim(game);
    frames(game, 30);
    assert!(near(game.held().unwrap().aim, 1.0), "{:?}", game.held());
}

#[test]
fn a_mount_that_declares_an_aim_zoom_magnifies_the_aimed_view_through_the_tangent() {
    let aspect = 16.0 / 9.0;
    let aimed_field = FOV_DEG * AIM_FOV_SHARE;
    // A 4x mount leaves a quarter of the tangent of half the aimed field: 16.95 degrees, so an
    // object is four times as many pixels, where a quarter of the degrees would be 15.4.
    let four = gamecraft_render::held::fov_zoomed_deg(aimed_field, 1.0, 4.0);
    assert!((four - 16.9528).abs() < 1e-3, "{four}");
    let mut game = first_person_of(walker_zooming(4.0));
    assert!(
        near(game.camera(aspect).fov_y_deg, FOV_DEG),
        "at the hip the mount magnifies nothing"
    );
    click_aim(&mut game);
    frames(&mut game, 7);
    // Half way to the sights the magnification is met along the way: between the two fields.
    let part = game.held().unwrap().aim;
    let halfway = game.camera(aspect).fov_y_deg;
    assert!(
        halfway < aimed_field && halfway > four,
        "{halfway} with the aim at {part}"
    );
    frames(&mut game, 23);
    let zoomed = game.camera(aspect).fov_y_deg;
    assert!(
        (zoomed - four).abs() < 1e-5,
        "{zoomed} on the sights, not {four}"
    );
    // A second click: the view's own field again.
    click_aim(&mut game);
    frames(&mut game, 30);
    assert!(near(game.camera(aspect).fov_y_deg, FOV_DEG));
    // A mount that declares 1 magnifies nothing: the aimed view is the one it always was.
    let mut game = first_person_of(walker_zooming(1.0));
    aimed(&mut game);
    assert!(
        near(game.camera(aspect).fov_y_deg, aimed_field),
        "{}",
        game.camera(aspect).fov_y_deg
    );
    // 50x would come under the narrowest field a camera has: it stops there, 5 degrees, and
    // the camera stays one the window can draw.
    let mut game = first_person_of(walker_zooming(50.0));
    aimed(&mut game);
    assert!(
        near(game.camera(aspect).fov_y_deg, gamecraft_render::FOV_MIN_DEG),
        "{}",
        game.camera(aspect).fov_y_deg
    );
    // The third person never magnifies.
    game.key(Key::ToggleView, true);
    game.key(Key::ToggleView, false);
    assert_eq!(game.view(), ViewMode::ThirdPerson);
    assert!(near(game.camera(aspect).fov_y_deg, FOV_DEG));
}

/// Degrees the view turns for 100 pixels of the mouse as the weapon lies now: 12 at the hip.
fn turned(game: &mut Game) -> f64 {
    let before = game.controls().yaw_deg();
    game.look(100.0, 0.0);
    let by = (before - game.controls().yaw_deg() + 180.0).rem_euclid(360.0) - 180.0;
    game.look(-100.0, 0.0);
    by
}

/// What 100 pixels turn, over what the picture shows (the tangent of half its height): the
/// share of the screen a thing in its middle moves by.
fn share_of_the_picture(game: &mut Game) -> f64 {
    let field = game.camera(16.0 / 9.0).fov_y_deg;
    turned(game) / (field / 2.0).to_radians().tan()
}

fn set(game: &mut Game, settings: serde_json::Value) {
    game.session_mut().run("ui.setting", &settings).unwrap();
}

#[test]
fn through_a_sight_that_magnifies_the_mouse_moves_the_picture_by_the_same_share_of_the_screen() {
    let mut plain = first_person_of(walker_zooming(1.0));
    assert!(near(turned(&mut plain), 12.0), "at the hip");
    aimed(&mut plain);
    assert!(
        near(turned(&mut plain), 12.0),
        "a sight that magnifies nothing turns as the hip does"
    );
    let share = share_of_the_picture(&mut plain);
    for (zoom, degrees) in [(1.5, 8.0), (4.0, 3.0)] {
        let mut game = first_person_of(walker_zooming(zoom));
        assert!(near(turned(&mut game), 12.0), "{zoom}x at the hip");
        aimed(&mut game);
        let by = turned(&mut game);
        assert!((by - degrees).abs() < 1e-4, "{zoom}x: {by}");
        let seen = share_of_the_picture(&mut game);
        assert!(
            (seen - share).abs() < 1e-4,
            "{zoom}x: {seen} against {share}"
        );
        // The third person magnifies nothing, so its mouse is not slowed.
        game.key(Key::ToggleView, true);
        game.key(Key::ToggleView, false);
        assert!(near(turned(&mut game), 12.0), "{zoom}x in the third person");
    }
    // 50x stops at the narrowest field a camera has, and the mouse with the picture.
    let mut game = first_person_of(walker_zooming(50.0));
    aimed(&mut game);
    let seen = share_of_the_picture(&mut game);
    assert!((seen - share).abs() < 1e-4, "50x: {seen} against {share}");
}

#[test]
fn the_slowing_through_a_sight_grows_as_the_weapon_comes_up_and_with_the_focus() {
    let mut game = first_person_of(walker_zooming(4.0));
    click_aim(&mut game);
    let mut last = turned(&mut game);
    for _ in 0..30 {
        game.frame(DT);
        let now = turned(&mut game);
        assert!(now <= last + 1e-9, "never faster on the way up: {now}");
        assert!(last - now < 6.0, "no jump: {last} to {now}");
        last = now;
    }
    assert!((last - 3.0).abs() < 1e-4, "{last}");
    // Held past a click, the view narrows further through the sight, and the mouse with it.
    let share = share_of_the_picture(&mut game);
    game.aim(true);
    frames(&mut game, 90);
    let focused = turned(&mut game);
    assert!(focused < last * 0.95, "{focused} against {last}");
    let seen = share_of_the_picture(&mut game);
    assert!((seen - share).abs() < 1e-4, "{seen} against {share}");
}

#[test]
fn the_player_s_own_factor_is_over_the_slowing_through_a_sight() {
    let mut game = first_person_of(walker_zooming(4.0));
    aimed(&mut game);
    set(&mut game, json!({"optic_sensitivity": 0.5}));
    assert!((turned(&mut game) - 1.5).abs() < 1e-4);
    set(
        &mut game,
        json!({"optic_sensitivity": 2, "mouse_sensitivity": 1.5}),
    );
    assert!((turned(&mut game) - 9.0).abs() < 1e-4);
    // The factor of plain sights is not the optic's.
    set(
        &mut game,
        json!({"optic_sensitivity": null, "mouse_sensitivity": null, "aim_sensitivity": 0.5}),
    );
    assert!((turned(&mut game) - 3.0).abs() < 1e-4);
}
