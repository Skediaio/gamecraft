//! A held item's view of its own in the window (`docs/design/held-weapon.md`, *Held view*),
//! GPU-free: raising eases the field of view from the view's own to the item's over the item's
//! time; while raised the character walks and neither fires nor aims nor runs; the compass card
//! follows the character's heading and settles within half a degree; a controls file may make
//! the key a toggle; the view lowers with a swap of the item, with the third person and with a
//! restart; and a press with nothing to raise is said.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach the helpers.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft::game::Game;
use gamecraft::input::{Key, LOOK_DEG_PER_PIXEL, MAX_LOOK_PIXELS};
use gamecraft::rig::ViewMode;
use gamecraft_engine::example_world;
use gamecraft_render::Cycle;
use gamecraft_sim::DT;
use gamecraft_world::Focus;
use gamecraft_world::attachments::Attachment;
use gamecraft_world::{Component, EntityId, Launcher, Model, World};
use serde_json::{Value, json};

fn close(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

fn frames(game: &mut Game, seconds: f64) -> u32 {
    let n = (seconds / DT).round() as u32;
    (0..n).map(|_| game.frame(DT)).sum()
}

/// Turns the view `deg` to the right by the mouse (clockwise seen from above: the character's
/// heading grows), in events the controls take whole: one event turns at most
/// [`MAX_LOOK_PIXELS`]' worth, 48 degrees.
fn turn_right(game: &mut Game, deg: f64) {
    let mut pixels = deg / LOOK_DEG_PER_PIXEL;
    while pixels > 0.0 {
        let step = pixels.min(MAX_LOOK_PIXELS);
        game.look(step, 0.0);
        pixels -= step;
    }
}

/// The example world with Scout carrying an item that declares `held_view`.
fn world_with(held_view: Value) -> World {
    let mut world = example_world();
    let scout = world.find("Scout").unwrap();
    let mut model = Model::of("models/soldier.glb");
    model.attachments.push(Attachment {
        held_view: Some(serde_json::from_value(held_view).unwrap()),
        ..Attachment::new("rifle", "models/binoculars.glb")
    });
    world
        .entity_mut(scout)
        .unwrap()
        .set_component(Component::Model(model));
    world
}

fn binoculars() -> Value {
    json!({"fov_deg": 8.0, "raise_s": 0.35})
}

fn compass() -> Value {
    json!({
    "zoom": 1,
    "needle": {"image": "ui/compass_card.png", "centre": [0.5, 0.5], "radius": 0.4,
               "turns_with": "heading", "settle_s": 0.6},
    "readouts": [{"value": "heading_deg", "at": [0.5, 0.82], "format": "000"}],
    "font": {"image": "ui/digits.png", "chars": "0123456789-", "height": 0.04},
    })
}

/// A game of `world` in the first person, with its first frames behind it.
fn playing(world: World) -> Game {
    let mut game = Game::new(world);
    game.key(Key::ToggleView, true);
    game.key(Key::ToggleView, false);
    frames(&mut game, 0.1);
    assert_eq!(game.view(), ViewMode::FirstPerson);
    game
}

fn scout(game: &Game) -> EntityId {
    game.player().unwrap()
}

/// The input the simulation holds for the player.
fn stored(game: &Game) -> Value {
    let player = scout(game);
    game.session()
        .live()
        .and_then(|sim| sim.input(player))
        .map(|input| {
            json!({"fire": input.fire, "aiming": input.aiming, "run": input.run,
                   "forward": input.forward})
        })
        .unwrap_or(Value::Null)
}

#[test]
fn raising_eases_the_field_of_view_from_the_view_s_own_to_the_item_s_over_its_time() {
    let mut game = playing(world_with(binoculars()));
    let aspect = 16.0 / 9.0;
    let base = game.camera(aspect).fov_y_deg;
    assert_eq!(base, 70.0, "the first person's own field of view");
    assert_eq!(game.held_view_raised(), 0.0);
    assert!(game.held_view_frame(640, 360).is_none());
    game.key(Key::RaiseHeld, true);
    // Raised for the rules from the first frame after the press; the press itself moves nothing.
    game.frame(0.0);
    assert!(
        game.held_view_asked_now(),
        "raised for the rules from the press"
    );
    assert_eq!(
        game.held_view_raised(),
        0.0,
        "nothing moves at the instant of the press"
    );
    assert_eq!(game.camera(aspect).fov_y_deg, 70.0);
    // One frame of half the raise time.
    game.frame(0.35 / 2.0);
    assert!(
        close(game.held_view_raised(), 0.5, 1e-9),
        "{}",
        game.held_view_raised()
    );
    assert!(
        close(game.camera(aspect).fov_y_deg, 39.0, 1e-9),
        "{}",
        game.camera(aspect).fov_y_deg
    );
    game.frame(0.35 / 2.0 + 1e-6);
    assert_eq!(game.held_view_raised(), 1.0);
    assert_eq!(game.camera(aspect).fov_y_deg, 8.0);
    frames(&mut game, 1.0);
    assert_eq!(
        game.camera(aspect).fov_y_deg,
        8.0,
        "it stays raised while held"
    );
    // What the renderer is told: the item's view, fully raised, over the whole frame.
    let frame = game.held_view_frame(640, 360).unwrap();
    assert_eq!(frame.raise, 1.0);
    assert!(frame.overlay);
    assert_eq!(
        frame.place,
        gamecraft_render::Transform::window(640.0, 360.0)
    );
    assert_eq!(frame.view.field_of_view_deg(70.0), 8.0);
    // Let go: back to the view's own field over the same time (the rules go with the frame).
    game.key(Key::RaiseHeld, false);
    game.frame(0.0);
    assert!(!game.held_view_asked_now());
    assert_eq!(
        game.camera(aspect).fov_y_deg,
        8.0,
        "nothing moves at the release"
    );
    game.frame(0.35 / 2.0);
    assert!(
        close(game.camera(aspect).fov_y_deg, 39.0, 1e-9),
        "{}",
        game.camera(aspect).fov_y_deg
    );
    game.frame(0.35 / 2.0 + 1e-6);
    assert_eq!(game.held_view_raised(), 0.0);
    assert_eq!(game.camera(aspect).fov_y_deg, 70.0);
    assert!(
        game.held_view_frame(640, 360).is_none(),
        "nothing to draw once lowered"
    );
    // A compass magnifies nothing: its field of view never moves, raised or not.
    let mut game = playing(world_with(compass()));
    game.key(Key::RaiseHeld, true);
    frames(&mut game, 1.0);
    assert_eq!(game.held_view_raised(), 1.0);
    assert_eq!(game.camera(aspect).fov_y_deg, 70.0);
    assert_eq!(game.held_view_frame(640, 360).unwrap().raise, 1.0);
}

#[test]
fn while_raised_the_character_walks_and_neither_fires_nor_aims_nor_runs() {
    let mut game = playing(world_with(binoculars()));
    let aspect = 16.0 / 9.0;
    game.key(Key::Forward, true);
    game.key(Key::Run, true);
    game.fire(true);
    game.aim(true);
    frames(&mut game, 0.5);
    let free = stored(&game);
    assert_eq!(
        free,
        json!({"fire": true, "aiming": true, "run": true, "forward": 1.0}),
        "before the raise everything goes through"
    );
    let aimed_fov = game.camera(aspect).fov_y_deg;
    // Half a second of the aim button is past its click: the view is on the sights and focused
    // (`held-weapon.md`, *Focus*): the base times the aim's share times the focus's.
    let plain = Focus::default();
    let focused = gamecraft_render::held::fov_focused_deg(70.0, 1.0, 1.0, plain, plain);
    assert_eq!(game.focus(), 1.0);
    assert!(
        close(aimed_fov, focused, 1e-9),
        "{aimed_fov} against {focused}"
    );
    game.key(Key::RaiseHeld, true);
    frames(&mut game, 0.5);
    assert_eq!(
        stored(&game),
        json!({"fire": false, "aiming": false, "run": false, "forward": 1.0}),
        "raised: walking at the walking pace, no fire, no aiming, no running"
    );
    assert_eq!(
        game.camera(aspect).fov_y_deg,
        8.0,
        "not on the sights either"
    );
    // The player still walks: about the walking pace for half a second.
    let before = game
        .session()
        .current_world()
        .entity(scout(&game))
        .unwrap()
        .position;
    frames(&mut game, 0.5);
    let after = game
        .session()
        .current_world()
        .entity(scout(&game))
        .unwrap()
        .position;
    let walked = (before[2] - after[2]).abs();
    let walk = gamecraft_world::Character::default().walk_speed_mps;
    assert!(
        walked > 0.4 * walk && walked < 0.65 * walk,
        "half a second at the walk: {walked} m (the walk is {walk} m/s)"
    );
    // Let go of the raise with the buttons still held: everything goes through again.
    game.key(Key::RaiseHeld, false);
    frames(&mut game, 0.5);
    assert_eq!(
        stored(&game),
        json!({"fire": true, "aiming": true, "run": true, "forward": 1.0})
    );
    game.fire(false);
    game.aim(false);
    game.key(Key::Forward, false);
    game.key(Key::Run, false);
}

/// The example world with Scout carrying the binoculars and a launcher of known numbers.
fn world_with_binoculars_and_a_gun() -> World {
    let mut world = world_with(binoculars());
    let scout = world.find("Scout").unwrap();
    world
        .entity_mut(scout)
        .unwrap()
        .set_component(Component::Launcher(Launcher {
            muzzle_velocity_mps: 900.0,
            ballistic_coefficient: 100_000.0,
            dispersion_mrad: 0.0,
            rate_s: 0.075,
            magazine: 30,
            reload_s: 2.4,
            max_flight_s: 3.0,
            ..Launcher::default()
        }));
    world
}

/// The two rules of the window's field of view meet (the merge of the held view and the focus,
/// with the shots the window keeps for the renderer): raised, the view is exactly the item's own
/// field, never the focus's multiple of it, because the window sends no `aiming` while raised;
/// let down with the aim button still held past its click, the focused field comes back. The
/// trigger held fires, and the shots kept carry the launcher's numbers for the fit of its clips
/// ([`gamecraft_render::Cycle`]); raised, the trigger is the player's hands and nothing is kept.
#[test]
fn a_raised_view_is_the_item_s_own_field_over_a_focused_aim_and_keeps_no_shots() {
    let mut game = playing(world_with_binoculars_and_a_gun());
    let aspect = 16.0 / 9.0;
    let plain = Focus::default();
    let focused = gamecraft_render::held::fov_focused_deg(70.0, 1.0, 1.0, plain, plain);
    let cycle = Some(Cycle {
        rate_s: 0.075,
        reload_s: 2.4,
    });
    // The aim button held past its click: on the sights and focused; the trigger held fires,
    // and every shot kept for the renderer carries the launcher's numbers.
    game.aim(true);
    game.fire(true);
    frames(&mut game, 0.5);
    assert!(
        close(game.camera(aspect).fov_y_deg, focused, 1e-9),
        "{} against {focused}",
        game.camera(aspect).fov_y_deg
    );
    let shots = game.take_shots();
    assert!(shots.len() >= 4, "{} shots in half a second", shots.len());
    assert!(shots.iter().all(|shot| shot.cycle == cycle), "{shots:?}");
    // Raised: exactly the item's field, with the aim button still held; no shot is kept.
    game.key(Key::RaiseHeld, true);
    frames(&mut game, 0.5);
    assert_eq!(game.held_view_raised(), 1.0);
    assert_eq!(
        game.camera(aspect).fov_y_deg,
        8.0,
        "the item's own field, not the focus's share of the way to it"
    );
    let kept = game.take_shots();
    assert!(kept.is_empty(), "raised: {kept:?}");
    // Let down with the aim button and the trigger still held: the focus is the aim button's
    // still, so the focused field comes back, and the shots with their numbers.
    game.key(Key::RaiseHeld, false);
    frames(&mut game, 1.0);
    assert_eq!(game.held_view_raised(), 0.0);
    assert_eq!(
        game.focus(),
        1.0,
        "the aim button is still held past its click"
    );
    assert!(
        close(game.camera(aspect).fov_y_deg, focused, 1e-9),
        "{} against {focused}",
        game.camera(aspect).fov_y_deg
    );
    let again = game.take_shots();
    assert!(
        again.len() >= 4 && again.iter().all(|shot| shot.cycle == cycle),
        "{} shots in a second, cycles kept: {again:?}",
        again.len()
    );
    game.fire(false);
    game.aim(false);
}

#[test]
fn the_card_follows_the_character_s_heading_and_settles_within_half_a_degree() {
    let mut game = playing(world_with(compass()));
    game.key(Key::RaiseHeld, true);
    frames(&mut game, 0.5);
    assert_eq!(
        game.held_view_card_deg(),
        0.0,
        "facing north: the card's mark is up"
    );
    assert_eq!(
        game.held_view_frame(640, 360).unwrap().values.heading_deg,
        0.0
    );
    // A turn to the east (clockwise seen from above: the mouse moved right by 90 degrees).
    turn_right(&mut game, 90.0);
    frames(&mut game, 0.6 + 1e-6);
    assert_eq!(
        game.held_view_frame(640, 360).unwrap().values.heading_deg,
        90.0,
        "the character faces east"
    );
    let card = game.held_view_card_deg();
    assert!(
        close(
            gamecraft_math::wrap_deg_signed(card - 270.0).abs(),
            0.0,
            0.5
        ),
        "facing east the card is within half a degree of 270 (its north mark to the left): {card}"
    );
    // The simulation says the same: sim.state gives the character's heading.
    let state = game.session_mut().run("sim.state", &json!({})).unwrap();
    let row = state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!(scout(&game).0))
        .unwrap();
    assert_eq!(row["heading_deg"], json!(90.0));
    assert_eq!(row["rotation_y_deg"], json!(270.0));
    assert_eq!(row["position"].as_array().unwrap().len(), 3);
    // On to 271 degrees: 181 further to the right.
    turn_right(&mut game, 181.0);
    frames(&mut game, 0.6 + 1e-6);
    let heading = game.held_view_frame(640, 360).unwrap().values.heading_deg;
    assert!(
        close(heading, 271.0, 1e-9),
        "the character faces 271: {heading}"
    );
    let card = game.held_view_card_deg();
    assert!(
        close(card, 89.0, 0.5),
        "facing 271 the card is within half a degree of 89: {card}"
    );
    let state = game.session_mut().run("sim.state", &json!({})).unwrap();
    let row = state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!(scout(&game).0))
        .unwrap();
    assert!(
        close(row["heading_deg"].as_f64().unwrap(), 271.0, 1e-9),
        "{row}"
    );
    // Lowered, the card is let go: raised again it takes the heading at once.
    game.key(Key::RaiseHeld, false);
    frames(&mut game, 0.5);
    assert_eq!(game.held_view_card_deg(), 0.0);
    game.key(Key::RaiseHeld, true);
    game.frame(0.0);
    let card = game.held_view_card_deg();
    assert!(close(card, 89.0, 1e-9), "on the heading at once: {card}");
    // Free look turns the head, not the body: the card stays with the body's facing. (Alt is
    // a hold: it is on after its 200 ms.)
    game.input(gamecraft_engine::controls::Input::AltLeft, true);
    frames(&mut game, 0.25);
    game.look(10.0 / LOOK_DEG_PER_PIXEL, 0.0);
    frames(&mut game, 0.7);
    assert!(
        close(game.held_view_card_deg(), 89.0, 0.5),
        "{}",
        game.held_view_card_deg()
    );
    game.input(gamecraft_engine::controls::Input::AltLeft, false);
}

#[test]
fn a_controls_file_makes_the_key_a_toggle_and_the_view_lowers_with_a_swap_or_the_third_person() {
    // Toggle: each press flips the view.
    let mut game = playing(world_with(binoculars()));
    let reply = game
        .control(
            r#"{"id": 1, "method": "engine.execute", "params": {"command": "input.bind",
               "params": {"action": "raise_held", "binding": {"input": "KeyB", "trigger":
               "toggle"}}}}"#,
        )
        .unwrap();
    let reply: Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(reply["ok"], json!(true), "{reply}");
    game.frame(0.0);
    let aspect = 16.0 / 9.0;
    game.key(Key::RaiseHeld, true);
    game.key(Key::RaiseHeld, false);
    frames(&mut game, 0.5);
    assert_eq!(game.held_view_raised(), 1.0, "toggled on by a tap");
    assert_eq!(game.camera(aspect).fov_y_deg, 8.0);
    game.key(Key::RaiseHeld, true);
    game.key(Key::RaiseHeld, false);
    frames(&mut game, 0.5);
    assert_eq!(game.held_view_raised(), 0.0, "toggled off by the next tap");
    // A swap of the item while raised (its view taken off): the view lowers over its time.
    game.key(Key::RaiseHeld, true);
    game.key(Key::RaiseHeld, false);
    frames(&mut game, 0.5);
    assert_eq!(game.held_view_raised(), 1.0);
    let reply = game
        .control(
            r#"{"id": 2, "method": "engine.execute", "params": {"command": "attachment.remove",
               "params": {"entity": "Scout", "path": ["rifle"]}}}"#,
        )
        .unwrap();
    let reply: Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(reply["ok"], json!(true), "{reply}");
    game.frame(0.0);
    assert!(
        !game.held_view_asked_now(),
        "the hands hold nothing with a view"
    );
    frames(&mut game, 0.5);
    assert_eq!(game.held_view_raised(), 0.0);
    assert_eq!(game.camera(aspect).fov_y_deg, 70.0);
    // The third person lowers it too, and a restart does.
    let mut game = playing(world_with(binoculars()));
    game.key(Key::RaiseHeld, true);
    frames(&mut game, 0.5);
    assert_eq!(game.held_view_raised(), 1.0);
    game.key(Key::ToggleView, true);
    game.key(Key::ToggleView, false);
    game.frame(0.0);
    assert!(!game.held_view_asked_now());
    frames(&mut game, 0.5);
    assert_eq!(game.held_view_raised(), 0.0);
    game.key(Key::ToggleView, true);
    game.key(Key::ToggleView, false);
    game.frame(0.0);
    assert_eq!(
        game.held_view_raised(),
        0.0,
        "back in the first person with the key held on: raised again"
    );
    frames(&mut game, 0.5);
    assert_eq!(game.held_view_raised(), 1.0);
    game.key(Key::Restart, true);
    game.key(Key::Restart, false);
    game.frame(0.0);
    assert_eq!(game.held_view_raised(), 0.0, "a restart begins lowered");
    assert_eq!(game.camera(aspect).fov_y_deg, 70.0);
}

#[test]
fn a_press_with_nothing_that_has_a_view_is_said_once() {
    let mut game = playing(example_world());
    let _ = game.take_notices();
    game.key(Key::RaiseHeld, true);
    game.frame(0.0);
    let told = game.take_notices();
    assert!(
        told.iter()
            .any(|t| t.contains("a view of its own to raise")),
        "{told:?}"
    );
    assert!(!game.held_view_asked_now());
    game.key(Key::RaiseHeld, false);
    game.key(Key::RaiseHeld, true);
    game.frame(0.0);
    assert!(
        game.take_notices()
            .iter()
            .any(|t| t.contains("a view of its own")),
        "said again at the next press"
    );
    // An item with a view says nothing.
    let mut game = playing(world_with(binoculars()));
    let _ = game.take_notices();
    game.key(Key::RaiseHeld, true);
    game.frame(0.0);
    assert!(game.take_notices().is_empty());
}
