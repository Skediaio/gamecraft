//! The order of a press on a game's start menu (`docs/design/ui.md`, *The start menu*): the
//! simulation starts, then the row's command changes the running world, so the rules that wait
//! for what it changed run and the document stays as it was read. The games are the examples
//! themselves, as a window opens them; no adapter is needed.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft::game::{Game, Start};
use gamecraft_engine::controls::Input;
use gamecraft_project::menu::{Catalog, Menu, MenuOp};
use gamecraft_world::World;
use serde_json::{Value, json};

fn example(folder: &str) -> Game {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(folder);
    let game = Game::from_project(&dir, &Start::default()).unwrap();
    assert!(game.at_start_menu() && !game.session().is_playing());
    game
}

/// Presses the row `id` as a click does, and runs it as the next frame does.
fn press(game: &mut Game, id: &str) -> Value {
    game.menu_op(&MenuOp::Activate {
        element: Some(id.into()),
        row: 0,
        defer: true,
    })
    .unwrap();
    game.menu_settle().unwrap().unwrap()
}

fn frames(game: &mut Game, count: usize) {
    for _ in 0..count {
        game.frame(1.0 / 60.0);
    }
}

fn var(game: &Game, name: &str) -> f64 {
    let vars = serde_json::to_value(&game.session().current_world().vars).unwrap();
    vars[name].as_f64().unwrap()
}

fn seated(game: &mut Game, who: &str) -> Value {
    game.session_mut()
        .run("entity.get", &json!({"id": who}))
        .unwrap()["seated"]
        .clone()
}

#[test]
fn spoilbank_s_start_seats_the_player_in_the_loader() {
    let mut game = example("spoilbank");
    press(&mut game, "play");
    frames(&mut game, 10);
    assert!(game.session().is_playing() && !game.menu_open());
    assert_eq!(var(&game, "phase"), 1.0);
    assert_eq!(var(&game, "begun"), 1.0, "the rule `start` did not run");
    assert_ne!(seated(&mut game, "Player"), Value::Null);
}

#[test]
fn ridgeback_s_play_starts_the_race_with_the_driver_in_the_car() {
    let mut game = example("ridgeback-run/project");
    press(&mut game, "play");
    frames(&mut game, 10);
    assert!(game.session().is_playing() && !game.menu_open());
    assert_eq!(var(&game, "next"), 1.0, "the rule `race` did not run");
    assert_ne!(seated(&mut game, "Driver"), Value::Null);
}

#[test]
fn ridgeback_s_race_in_the_rain_leaves_the_start_menu() {
    let mut game = example("ridgeback-run/project");
    press(&mut game, "play_wet");
    frames(&mut game, 10);
    assert_eq!(var(&game, "wet"), 1.0);
    assert_eq!(var(&game, "phase"), 1.0, "the rule `weather` did not run");
    assert!(game.session().is_playing() && !game.menu_open());
    assert_eq!(game.session().current_world().environment.rain, 1.0);
    assert_ne!(seated(&mut game, "Driver"), Value::Null);
}

#[test]
fn a_start_leaves_the_document_as_it_was_and_a_restart_asks_again() {
    let mut game = example("spoilbank");
    let document = game.session().document().clone();
    let (undo, revision) = (game.session().undo_left(), game.session().revision());
    press(&mut game, "play");
    frames(&mut game, 10);
    assert!(
        *game.session().document() == document,
        "Start changed the document"
    );
    assert_eq!(game.session().undo_left(), undo, "Start is no step to undo");
    assert_eq!(game.session().revision(), revision);
    game.restart();
    frames(&mut game, 2);
    assert_eq!(var(&game, "phase"), 0.0);
    assert_eq!(
        game.session().open_menu().map(|(menu, _)| menu),
        Some("start")
    );
    // It waits for its Play: Escape and the inventory's key leave it, and no tick passes.
    for key in [Input::Escape, Input::KeyI] {
        game.input(key, true);
        game.input(key, false);
    }
    frames(&mut game, 10);
    assert_eq!(
        game.session().open_menu().map(|(menu, _)| menu),
        Some("start")
    );
    assert_eq!(game.session().live().unwrap().tick(), 0);
    // The same press begins the game again.
    press(&mut game, "play");
    frames(&mut game, 10);
    assert!(!game.menu_open());
    assert_ne!(seated(&mut game, "Player"), Value::Null);
}

/// A game whose start menu opens by no condition and does not say `pause`: a level to choose
/// on a menu of its own, a row whose command is refused, and Play.
fn choosing() -> Game {
    let menu = |id: &str, items: Value| {
        let text = json!({"gamecraft_menu": 1, "id": id,
            "screens": [{"id": "main", "title": id, "columns": [{"items": items}]}]});
        std::sync::Arc::new(Menu::parse(&text.to_string(), id).unwrap())
    };
    let set = |id: &str, command: &str, params: Value| {
        json!({"kind": "button", "id": id, "text": id,
               "act": {"op": "command", "command": command, "params": params}})
    };
    let mut catalog = Catalog::engine();
    catalog.add_pack(
        "t",
        &[
            menu(
                "start",
                json!([
                    {"kind": "button", "id": "play", "text": "Play", "act": {"op": "resume"}},
                    {"kind": "button", "id": "levels", "text": "Levels",
                     "act": {"op": "open", "menu": "levels"}},
                    set("broken", "entity.remove", json!({"id": "Nobody"})),
                ]),
            ),
            menu(
                "levels",
                json!([
                    set("hard", "var.set", json!({"name": "level", "value": 3})),
                    {"kind": "button", "id": "back", "text": "Back", "act": {"op": "back"}},
                ]),
            ),
        ],
    );
    let mut game = Game::open(World::new("Choosing", 1), &Start::default()).unwrap();
    game.session_mut().set_menus(catalog);
    game.session_mut().ui_close();
    game.session_mut().ui_open_menu("start", None).unwrap();
    assert!(game.at_start_menu());
    game
}

#[test]
fn a_choice_on_a_menu_opened_from_the_start_menu_is_for_the_game_that_begins() {
    let mut game = choosing();
    let document = game.session().document().clone();
    press(&mut game, "levels");
    assert!(
        !game.session().is_playing(),
        "opening a menu starts nothing"
    );
    press(&mut game, "hard");
    frames(&mut game, 10);
    assert_eq!(var(&game, "level"), 3.0);
    assert!(*game.session().document() == document);
    let tick = |game: &Game| game.session().live().unwrap().tick();
    assert_eq!(tick(&game), 0, "the game waits behind both menus");
    press(&mut game, "back");
    frames(&mut game, 10);
    assert_eq!(tick(&game), 0);
    press(&mut game, "play");
    frames(&mut game, 10);
    assert!(tick(&game) > 0 && !game.menu_open());
    assert_eq!(var(&game, "level"), 3.0);
}

#[test]
fn a_refused_command_of_the_start_menu_leaves_nothing_playing() {
    let mut game = choosing();
    let document = game.session().document().clone();
    let answer = press(&mut game, "broken");
    assert_eq!(answer["sent"][0]["ok"], json!(false), "{answer}");
    assert!(game.at_start_menu());
    assert!(*game.session().document() == document);
    assert_eq!(game.menu_state()["result"]["ok"], json!(false));
}

/// The recipe of `docs/menus.md` for a Play again without a press on the start menu.
#[test]
fn a_restart_goes_straight_into_play_when_the_start_menu_opens_by_no_condition() {
    let mut game = choosing();
    assert!(
        !game.keys_line_shows(),
        "the keys' line is under the menu's foot"
    );
    press(&mut game, "play");
    frames(&mut game, 10);
    assert!(game.keys_line_shows());
    game.restart();
    frames(&mut game, 10);
    assert!(game.session().is_playing() && !game.menu_open());
    assert!(game.session().live().unwrap().tick() > 0);
}

/// The recipe of `docs/menus.md` for a "Play again" straight into play and a "Main menu" on one
/// screen of a game whose start menu opens by a condition: Spoilbank with such a menu added.
#[test]
fn a_restart_with_commands_goes_straight_into_play_and_a_plain_one_to_the_start_menu() {
    let mut game = example("spoilbank");
    // A window's game: its host leaves a restart to the window.
    game.set_frame(Box::new(gamecraft::control::LatestFrame::new()));
    let over = json!({"gamecraft_menu": 1, "id": "over", "pause": true,
    "screens": [{"id": "main", "title": "Over", "columns": [{"items": [
        {"kind": "button", "id": "again", "text": "Play again",
         "act": {"op": "restart", "then": [
            {"command": "var.set", "params": {"name": "phase", "value": 1}}]}},
        {"kind": "button", "id": "main", "text": "Main menu", "act": {"op": "restart"}},
        {"kind": "button", "id": "wrong", "text": "Wrong",
         "act": {"op": "restart", "then": [
            {"command": "entity.remove", "params": {"id": "Nobody"}}]}},
    ]}]}]});
    let mut catalog = game.session().menus().clone();
    catalog.add_pack(
        "t",
        &[std::sync::Arc::new(
            Menu::parse(&over.to_string(), "over").unwrap(),
        )],
    );
    game.session_mut().set_menus(catalog);
    let document = game.session().document().clone();
    press(&mut game, "play");
    frames(&mut game, 10);
    // As the window's frame does with a press: the row runs, then the restart is taken.
    let ask = |game: &mut Game, row: &str| {
        game.session_mut().ui_open_menu("over", None).unwrap();
        press(game, row);
        let then = game.take_restart().unwrap();
        game.restart_then(&then);
        assert!(game.take_restart().is_none(), "taken once");
    };
    let menu = |game: &Game| game.session().open_menu().map(|(id, _)| id.to_string());

    ask(&mut game, "again");
    assert_eq!(game.session().live().unwrap().tick(), 0);
    for _ in 0..10 {
        assert_eq!(menu(&game), None, "a menu showed for a frame");
        frames(&mut game, 1);
    }
    assert_eq!(var(&game, "begun"), 1.0, "the rule `start` did not run");
    assert_ne!(seated(&mut game, "Player"), Value::Null);
    assert!(*game.session().document() == document);

    ask(&mut game, "main");
    frames(&mut game, 10);
    assert_eq!(menu(&game).as_deref(), Some("start"));
    assert_eq!(game.session().live().unwrap().tick(), 0);
    press(&mut game, "play");
    frames(&mut game, 10);
    assert_eq!(menu(&game), None);

    ask(&mut game, "wrong");
    assert_eq!(menu(&game).as_deref(), Some("start"));
    let refusal = game.menu_state()["refusal"].to_string();
    assert!(refusal.contains("Nobody"), "{refusal}");
}

/// `ui.act` over the window's control channel: what it answered under `result`.
fn told(game: &mut Game, params: Value) -> Value {
    let line = json!({"id": 1, "method": "engine.execute",
        "params": {"command": "ui.act", "params": params}});
    let reply = game.control(&line.to_string()).unwrap();
    let reply: Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(reply["ok"], json!(true), "{reply}");
    reply["result"].clone()
}

#[test]
fn an_agent_on_the_control_channel_plays_the_game_a_person_plays() {
    let state = |game: &Game| {
        let sim = game.session().live().unwrap();
        (sim.tick(), sim.state_hash().to_string())
    };
    let mut person = example("spoilbank");
    press(&mut person, "play");
    let phase = json!({"op": "command", "command": "var.set",
                       "params": {"name": "phase", "value": 1}});
    for act in [json!({"op": "activate", "element": "play"}), phase] {
        let mut agent = example("spoilbank");
        agent.set_frame(Box::new(gamecraft::control::LatestFrame::new()));
        let document = agent.session().document().clone();
        let answer = told(&mut agent, act);
        assert_eq!(answer["sent"][0]["command"], json!("sim.start"), "{answer}");
        assert_eq!(answer["sent"][1]["command"], json!("var.set"), "{answer}");
        assert!(agent.session().is_playing() && !agent.menu_open());
        assert!(*agent.session().document() == document);
        assert_eq!(state(&agent), state(&person));
        frames(&mut agent, 10);
        assert_eq!(var(&agent, "begun"), 1.0, "the rule `start` did not run");
        assert_ne!(seated(&mut agent, "Player"), Value::Null);
    }
}

#[test]
fn the_control_channel_leaves_nothing_playing_after_a_refusal_and_resume_plays() {
    let mut game = choosing();
    game.set_frame(Box::new(gamecraft::control::LatestFrame::new()));
    let document = game.session().document().clone();
    let answer = told(&mut game, json!({"op": "activate", "element": "broken"}));
    assert_eq!(answer["sent"].as_array().unwrap().len(), 1, "{answer}");
    assert_eq!(answer["sent"][0]["ok"], json!(false), "{answer}");
    assert_eq!(answer["result"]["ok"], json!(false), "{answer}");
    assert!(game.at_start_menu());
    assert!(*game.session().document() == document);
    // A choice on a menu behind it, then Play.
    told(&mut game, json!({"op": "activate", "element": "levels"}));
    told(&mut game, json!({"op": "activate", "element": "hard"}));
    told(&mut game, json!({"op": "back"}));
    told(&mut game, json!({"op": "activate", "element": "play"}));
    frames(&mut game, 10);
    assert!(game.session().is_playing() && !game.menu_open());
    assert_eq!(var(&game, "level"), 3.0);
    assert!(*game.session().document() == document);
    // And from nothing playing, Play alone.
    let mut game = choosing();
    game.set_frame(Box::new(gamecraft::control::LatestFrame::new()));
    let answer = told(&mut game, json!({"op": "resume"}));
    assert_eq!(answer["sent"][0]["command"], json!("sim.start"), "{answer}");
    frames(&mut game, 10);
    assert!(game.session().live().unwrap().tick() > 0);
}
