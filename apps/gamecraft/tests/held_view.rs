//! A held item's view of its own in the window (`docs/design/held-weapon.md`, *Held view*),
//! GPU-free: raising eases the field of view from the view's own to the item's over the item's
//! time; while raised the character walks and neither fires nor aims nor runs; the raised view
//! is exactly the item's field over an aim and over a focus, and keeps no shot; the compass card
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
use gamecraft_engine::controls::Input;
use gamecraft_engine::example_world;
use gamecraft_render::Cycle;
use gamecraft_sim::DT;
use gamecraft_world::Focus;
use gamecraft_world::attachments::Attachment;
use gamecraft_world::{
    Component, Container, EntityDraft, EntityId, Item, Launcher, Light, Model, Slot, World,
};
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

/// Runs `command` with `params` over the control channel, as an agent does; its result.
fn execute(game: &mut Game, command: &str, params: Value) -> Value {
    let line = json!({"id": 1, "method": "engine.execute", "params": {"command": command, "params": params}});
    let reply: Value = serde_json::from_str(&game.control(&line.to_string()).unwrap()).unwrap();
    assert_eq!(reply["ok"], json!(true), "{reply}");
    reply["result"].clone()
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
    // A click of the aim button toggles the aim; a hold past the click would focus the view
    // instead, without toggling it (`held-weapon.md`, *Focus*).
    game.aim(true);
    game.aim(false);
    frames(&mut game, 0.5);
    let free = stored(&game);
    assert_eq!(
        free,
        json!({"fire": true, "aiming": true, "run": true, "forward": 1.0}),
        "before the raise everything goes through"
    );
    let aimed_fov = game.camera(aspect).fov_y_deg;
    assert!(close(aimed_fov, 70.0 * 0.88, 1e-9), "{aimed_fov}");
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

/// The example world with Scout carrying the binoculars and a flashlight that is off.
fn world_with_binoculars_and_a_flashlight() -> World {
    let mut world = world_with(binoculars());
    let scout = world.find("Scout").unwrap();
    world
        .entity_mut(scout)
        .unwrap()
        .set_component(Component::Light(Light {
            cone_deg: Some(40.0),
            on: false,
            ..Light::default()
        }));
    world
}

/// Whether the player's flashlight shines by the simulation's word (`None` while it carries
/// no light).
fn lamp_on(game: &mut Game, player: EntityId) -> Option<bool> {
    let reply = game
        .session_mut()
        .run("sim.state", &json!({"hash": false}))
        .unwrap();
    reply["characters"]
        .as_array()
        .and_then(|list| list.iter().find(|c| c["id"] == json!(player.0)))
        .and_then(|c| c.get("lamp_on"))
        .and_then(Value::as_bool)
}

/// The raised view keeps the player's hands off the trigger and the sights, not off the rest
/// of what they carry (`game.rs`, `send_input`): a press of the flashlight's key switches the
/// lamp while the view is raised and the renderer is handed the switched lamp, while the
/// trigger held all along fires nothing.
#[test]
fn while_a_view_is_raised_the_flashlight_switches_and_the_trigger_still_fires_nothing() {
    let mut game = playing(world_with_binoculars_and_a_flashlight());
    let player = scout(&game);
    assert_eq!(
        lamp_on(&mut game, player),
        Some(false),
        "off, as the document says"
    );
    game.fire(true);
    game.key(Key::RaiseHeld, true);
    frames(&mut game, 0.1);
    assert!(game.held_view_asked_now());
    game.input(Input::KeyL, true);
    frames(&mut game, 0.1);
    assert_eq!(
        stored(&game)["fire"],
        json!(false),
        "raised: the trigger held fires nothing"
    );
    assert_eq!(
        lamp_on(&mut game, player),
        Some(true),
        "and the press of the flashlight still reaches the simulation"
    );
    let (lamps, look) = game.lamps();
    assert_eq!(lamps.get(&player), Some(&true), "handed to the renderer");
    assert_eq!(
        look.map(|(id, _)| id),
        Some(player),
        "along the player's look"
    );
    game.input(Input::KeyL, false);
    frames(&mut game, 0.1);
    assert_eq!(
        lamp_on(&mut game, player),
        Some(true),
        "let go: the lamp stays on"
    );
    game.input(Input::KeyL, true);
    frames(&mut game, 0.1);
    assert_eq!(
        lamp_on(&mut game, player),
        Some(false),
        "a second press, raised or not: off"
    );
    game.input(Input::KeyL, false);
    game.key(Key::RaiseHeld, false);
    game.fire(false);
}

/// The two rules of the window's field of view meet (the merge of the held view with the
/// focus, and with the shots the window keeps for the renderer). A click of the aim button
/// toggles the aim (the view eases to the sights); the button held past its click focuses the
/// view instead, without toggling the aim. Raised, the view is exactly the item's own field,
/// never the focus's share of the way to it, because the window sends no `aiming` while
/// raised; let down, the view comes back to what the button asks for still. The trigger held
/// fires, and every shot kept carries the launcher's numbers for the fit of its clips
/// ([`gamecraft_render::Cycle`]); raised, the trigger is the player's hands and nothing is kept.
#[test]
fn a_raised_view_is_the_item_s_own_field_over_an_aim_and_a_focus_and_keeps_no_shots() {
    let mut game = playing(world_with_binoculars_and_a_gun());
    let aspect = 16.0 / 9.0;
    let plain = Focus::default();
    let on_the_sights = gamecraft_render::held::fov_focused_deg(70.0, 1.0, 0.0, plain, plain);
    let focused_at_the_hip = gamecraft_render::held::fov_focused_deg(70.0, 0.0, 1.0, plain, plain);
    assert!(close(on_the_sights, 70.0 * 0.88, 1e-9));
    assert!(close(focused_at_the_hip, 70.0 * 0.67, 1e-9));
    let cycle = Some(Cycle {
        rate_s: 0.075,
        reload_s: 2.4,
    });
    // On the sights by a click, the trigger held: the shots kept carry the launcher's numbers.
    game.aim(true);
    game.aim(false);
    game.fire(true);
    frames(&mut game, 0.5);
    assert_eq!(game.focus(), 0.0, "a click does not focus");
    assert!(
        close(game.camera(aspect).fov_y_deg, on_the_sights, 1e-9),
        "{} against {on_the_sights}",
        game.camera(aspect).fov_y_deg
    );
    let shots = game.take_shots();
    assert!(shots.len() >= 4, "{} shots in half a second", shots.len());
    assert!(shots.iter().all(|shot| shot.cycle == cycle), "{shots:?}");
    // Raised: exactly the item's field; no fire and no shot kept.
    game.key(Key::RaiseHeld, true);
    frames(&mut game, 0.5);
    assert_eq!(game.held_view_raised(), 1.0);
    assert_eq!(
        game.camera(aspect).fov_y_deg,
        8.0,
        "the item's own field, not the sights' share of the way to it"
    );
    assert_eq!(stored(&game)["fire"], json!(false));
    let kept = game.take_shots();
    assert!(kept.is_empty(), "raised: {kept:?}");
    // Let down with the trigger held: back on the sights, and the shots with their numbers.
    game.key(Key::RaiseHeld, false);
    frames(&mut game, 1.0);
    assert_eq!(game.held_view_raised(), 0.0);
    assert_eq!(
        stored(&game)["aiming"],
        json!(true),
        "the aim is still toggled on"
    );
    assert!(
        close(game.camera(aspect).fov_y_deg, on_the_sights, 1e-9),
        "{} against {on_the_sights}",
        game.camera(aspect).fov_y_deg
    );
    let again = game.take_shots();
    assert!(
        again.len() >= 4 && again.iter().all(|shot| shot.cycle == cycle),
        "{} shots in a second, cycles kept: {again:?}",
        again.len()
    );
    game.fire(false);
    // A second click: off the sights.
    game.aim(true);
    game.aim(false);
    frames(&mut game, 0.5);
    assert_eq!(stored(&game)["aiming"], json!(false));
    assert_eq!(game.camera(aspect).fov_y_deg, 70.0);
    // The button held past its click: the view focuses, at the hip, and the aim is not toggled.
    game.aim(true);
    frames(&mut game, 0.5);
    assert!(game.focusing());
    assert_eq!(game.focus(), 1.0);
    assert_eq!(
        stored(&game)["aiming"],
        json!(false),
        "a hold does not toggle the aim"
    );
    assert!(
        close(game.camera(aspect).fov_y_deg, focused_at_the_hip, 1e-9),
        "{} against {focused_at_the_hip}",
        game.camera(aspect).fov_y_deg
    );
    // Raised with the button still held: exactly the item's field again; let down, the focus
    // is the button's still, so the focused field comes back; let go, the view's own.
    game.key(Key::RaiseHeld, true);
    frames(&mut game, 0.5);
    assert_eq!(game.camera(aspect).fov_y_deg, 8.0);
    game.key(Key::RaiseHeld, false);
    frames(&mut game, 1.0);
    assert_eq!(
        game.focus(),
        1.0,
        "the aim button is still held past its click"
    );
    assert!(
        close(game.camera(aspect).fov_y_deg, focused_at_the_hip, 1e-9),
        "{} against {focused_at_the_hip}",
        game.camera(aspect).fov_y_deg
    );
    game.aim(false);
    frames(&mut game, 0.5);
    assert!(!game.focusing());
    assert_eq!(game.camera(aspect).fov_y_deg, 70.0);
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

/// The example world with nothing in the Scout's hands: no launcher, no weapon slots.
fn unarmed_world() -> World {
    let mut world = example_world();
    let scout = world.find("Scout").unwrap();
    let entity = world.entity_mut(scout).unwrap();
    let _ = entity.remove_component("launcher");
    let _ = entity.remove_component("weapons");
    world
}

#[test]
fn a_press_with_nothing_that_has_a_view_is_said_once() {
    let mut game = playing(unarmed_world());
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

/// With a weapon in the hands and nothing that has a view, the key says nothing and lowers
/// the weapon on a toggle (`sim.input`'s `raise_held`; `design/held-weapon.md`, *Lowered on
/// a toggle*); with both, the view is raised, as before.
#[test]
fn with_a_weapon_in_the_hands_the_key_lowers_it_and_says_nothing() {
    let mut game = playing(example_world());
    let _ = game.take_notices();
    game.key(Key::RaiseHeld, true);
    frames(&mut game, 0.1);
    assert!(
        game.take_notices().is_empty(),
        "the weapon is lowered instead"
    );
    let player = scout(&game);
    assert_eq!(
        game.weapon_down().get(&player).map(|d| d.lowered),
        Some(1.0),
        "lowered by the toggle"
    );
    assert!(!game.held_view_asked_now());
    game.key(Key::RaiseHeld, false);
    // Both: the view is raised, the weapon stays up.
    let mut game = playing(world_with_binoculars_and_a_gun());
    let _ = game.take_notices();
    game.key(Key::RaiseHeld, true);
    frames(&mut game, 0.5);
    assert_eq!(game.held_view_raised(), 1.0, "the view is raised");
    assert!(
        !game.weapon_down().contains_key(&player),
        "the weapon stays up"
    );
}

/// Degrees the view turns for 100 pixels of the mouse now: 12 with nothing raised.
fn turned(game: &mut Game) -> f64 {
    let before = game.controls().yaw_deg();
    game.look(100.0, 0.0);
    let by = (before - game.controls().yaw_deg() + 180.0).rem_euclid(360.0) - 180.0;
    game.look(-100.0, 0.0);
    by
}

fn set(game: &mut Game, settings: Value) {
    game.session_mut().run("ui.setting", &settings).unwrap();
}

/// Raised, the mouse turns by what the picture shows, as through a sight on a weapon: the
/// share of the plain aimed view's turn (`docs/design/locale.md`, *Through a sight that
/// magnifies*), with the player's factor over it.
#[test]
fn a_raised_view_that_magnifies_slows_the_mouse_as_a_sight_does() {
    let mut game = playing(world_with(binoculars()));
    assert!(close(turned(&mut game), 12.0, 1e-9));
    set(&mut game, json!({"aim_sensitivity": 0.5}));
    assert!(close(turned(&mut game), 12.0, 1e-9), "nothing is raised");
    game.key(Key::RaiseHeld, true);
    let mut last = 12.0;
    for _ in 0..40 {
        game.frame(DT);
        let now = turned(&mut game);
        assert!(now <= last + 1e-9 && last - now < 3.0, "{last} to {now}");
        last = now;
    }
    assert_eq!(game.camera(16.0 / 9.0).fov_y_deg, 8.0);
    // tan(4) over tan(30.8), of 12 degrees: 8 degrees against the plain aimed 61.6.
    assert!(close(last, 1.40764, 1e-4), "{last}");
    set(&mut game, json!({"optic_sensitivity": 0.5}));
    assert!(close(turned(&mut game), last / 2.0, 1e-9));
    game.key(Key::RaiseHeld, false);
    frames(&mut game, 0.6);
    assert!(close(turned(&mut game), 12.0, 1e-9), "lowered");
    // A view that magnifies nothing (a compass) slows nothing, whatever the factor.
    let mut game = playing(world_with(compass()));
    set(&mut game, json!({"optic_sensitivity": 0.5}));
    game.key(Key::RaiseHeld, true);
    frames(&mut game, 0.6);
    assert_eq!(game.held_view_raised(), 1.0);
    assert!(close(turned(&mut game), 12.0, 1e-9));
}

// ---- an item's view of its own (`item.held_view`, 2026-12-31) ----

/// The example world with Scout unarmed (no launcher), given a soldier's model and a
/// container whose `hands` is a weapon slot holding `Binoculars`: an item whose `item`
/// declares `view` and whose model carries a mount declaring `mount_view` (each `None` when
/// left out). The binoculars, by id.
fn kit_world(view: Option<Value>, mount_view: Option<Value>) -> (World, EntityId) {
    let mut world = unarmed_world();
    let scout = world.find("Scout").unwrap();
    let entity = world.entity_mut(scout).unwrap();
    entity.set_component(Component::Model(Model::of("models/soldier.glb")));
    let mut model = Model::of("models/binoculars.glb");
    if let Some(mount_view) = mount_view {
        model.attachments.push(Attachment {
            held_view: Some(serde_json::from_value(mount_view).unwrap()),
            ..Attachment::new("top", "models/sight.glb")
        });
    }
    let item = Item {
        held_view: view.map(|v| serde_json::from_value(v).unwrap()),
        ..Item::default()
    };
    let binoculars = world
        .add_entity(EntityDraft {
            name: "Binoculars".into(),
            components: vec![Component::Item(item), Component::Model(model)],
            ..EntityDraft::default()
        })
        .unwrap();
    world
        .entity_mut(scout)
        .unwrap()
        .set_component(Component::Container(Container {
            held: Some("hands".into()),
            slots: vec![Slot {
                weapon_key: Some(1),
                max_count: Some(1),
                ..Slot::named("hands")
            }],
            ..Container::default()
        }));
    world.stow(binoculars, scout, "hands").unwrap();
    (world, binoculars)
}

/// Binoculars taken in the hand from a weapon slot are raised by `raise_held` through the view
/// the item declares (`item.held_view`), as a mount's view is: the field of view eases to the
/// item's, the frame carries the item's view, and the view lowers when the hands are emptied.
/// The item's own view is the one raised when a mount on the item declares one too.
#[test]
fn an_item_in_the_hand_raises_the_view_it_declares_and_lowers_with_empty_hands() {
    let (world, binoculars) = kit_world(Some(binoculars()), Some(json!({"fov_deg": 5.0})));
    let mut game = playing(world);
    let aspect = 16.0 / 9.0;
    assert_eq!(game.camera(aspect).fov_y_deg, 70.0);
    game.key(Key::RaiseHeld, true);
    frames(&mut game, 0.5);
    assert_eq!(
        game.held_view_raised(),
        1.0,
        "raised from the first frame on"
    );
    assert_eq!(
        game.camera(aspect).fov_y_deg,
        8.0,
        "the item's own field, not the sight's on it"
    );
    let frame = game.held_view_frame(640, 360).unwrap();
    assert_eq!(frame.view.field_of_view_deg(70.0), 8.0);
    assert!(frame.overlay);
    // The item is still stowed in the world: nothing of this is the document's.
    assert!(game.session().current_world().is_stowed(binoculars));
    // Empty hands: the view lowers over the item's time.
    let scout = scout(&game);
    execute(
        &mut game,
        "entity.set_component",
        json!({"id": scout.0, "component": {"type": "container",
            "slots": [{"name": "hands", "weapon_key": 1, "max_count": 1, "items": [binoculars.0]}]}}),
    );
    game.frame(0.0);
    assert!(
        !game.held_view_asked_now(),
        "nothing in the hands has a view"
    );
    frames(&mut game, 0.5);
    assert_eq!(game.held_view_raised(), 0.0);
    assert_eq!(game.camera(aspect).fov_y_deg, 70.0);
    // A compass in the hand, raised: its view never narrows the field, and its card turns.
    let (world, _) = kit_world(Some(compass()), None);
    let mut game = playing(world);
    game.key(Key::RaiseHeld, true);
    frames(&mut game, 0.5);
    assert_eq!(game.held_view_raised(), 1.0);
    assert_eq!(game.camera(aspect).fov_y_deg, 70.0);
    turn_right(&mut game, 90.0);
    frames(&mut game, 2.0);
    let card = game.held_view_card_deg();
    assert!(
        close(card, 270.0, 0.5),
        "the card's north mark points north: {card}"
    );
}

/// Without a view of its own on the item, a view on a model mounted on it is not raised (a
/// deeper mount's, as on a launcher character), and the press says so once.
#[test]
fn a_view_on_a_mount_of_the_item_alone_is_not_raised() {
    let (world, _) = kit_world(None, Some(json!({"fov_deg": 5.0})));
    let mut game = playing(world);
    let _ = game.take_notices();
    game.key(Key::RaiseHeld, true);
    game.frame(0.0);
    assert!(!game.held_view_asked_now());
    assert!(
        game.take_notices()
            .iter()
            .any(|t| t.contains("an item's or an attachment's `held_view`")),
        "said once per press"
    );
}
