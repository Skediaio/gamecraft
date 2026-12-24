//! Every example's own "Play again" goes straight into play, as a window does it: no start menu
//! in between (`docs/menus.md`, *A start menu, and Play again*). An example whose button shows
//! the start menu, or that has none, is named here with its reason. No adapter is needed.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft::control::LatestFrame;
use gamecraft::game::{Game, Start};
use gamecraft_project::menu::{Kind, Menu, MenuOp};
use serde_json::json;
use std::path::{Path, PathBuf};

/// The examples whose `restart` leads to the start menu, and why.
const TO_THE_START_MENU: [(&str, &str); 2] = [
    (
        "kindle-isle",
        "its button is Menu, the way to the start menu; playing again is a vote of the players, \
         a press of an action",
    ),
    (
        "ridgeback-run/project",
        "the weather of the race is chosen on the start menu",
    ),
];

/// The examples with a start menu and no `restart` on any of theirs, and why.
const NO_RESTART: [(&str, &str); 2] = [
    ("hud-demo", "a show of the HUD, which does not end"),
    (
        "mirror-garden/project",
        "its levels are grown again in the running world, by a variable",
    ),
];

/// The packs of examples that have a start menu, by their folder under `examples/`.
fn packs() -> Vec<(String, PathBuf)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&root).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        for folder in [name.clone(), format!("{name}/project")] {
            let dir = root.join(&folder);
            if dir.join("pack.json").is_file() && dir.join("menus/start.json").is_file() {
                out.push((folder, dir));
            }
        }
    }
    out.sort();
    out
}

fn frames(game: &mut Game, count: usize) {
    for _ in 0..count {
        game.frame(1.0 / 60.0);
    }
}

fn open_menu(game: &Game) -> Option<String> {
    game.session().open_menu().map(|(id, _)| id.to_string())
}

/// The game of an example after Play on its start menu, ten frames on.
fn played(dir: &Path) -> Game {
    let mut game = Game::from_project(dir, &Start::default()).unwrap();
    // A window's game: its host leaves a restart to the window.
    game.set_frame(Box::new(LatestFrame::new()));
    assert!(game.at_start_menu());
    game.menu_op(&MenuOp::Activate {
        element: Some("play".into()),
        row: 0,
        defer: true,
    })
    .unwrap();
    game.menu_settle().unwrap().unwrap();
    frames(&mut game, 10);
    assert!(game.session().is_playing() && open_menu(&game).is_none());
    game
}

/// The tick and the hash of what plays.
fn state(game: &Game) -> (u64, String) {
    let sim = game.session().live().unwrap();
    (sim.tick(), sim.state_hash().to_string())
}

#[test]
fn play_again_of_every_example_goes_straight_into_play() {
    let packs = packs();
    let folders: Vec<&str> = packs.iter().map(|(folder, _)| folder.as_str()).collect();
    for (folder, _) in TO_THE_START_MENU.iter().chain(&NO_RESTART) {
        assert!(folders.contains(folder), "{folder} is not in {folders:?}");
    }
    let mut pressed = 0;
    for (folder, dir) in &packs {
        let named = |list: &[(&str, &str)]| list.iter().any(|(name, _)| name == folder);
        let mut game = played(dir);
        let first = state(&game);
        // The restarts of its menus: the menu, the button and what it does.
        let mut restarts = Vec::new();
        for entry in &game.session().menus().menus {
            for item in entry.menu.screens.iter().flat_map(Menu::items) {
                if let Kind::Button { act, .. } = &item.kind
                    && let Ok(MenuOp::Restart { then }) = MenuOp::from_params(act)
                {
                    let at = format!("{folder}: {}.{}", entry.menu.id, item.id);
                    restarts.push((at, entry.menu.id.clone(), MenuOp::Restart { then }));
                }
            }
        }
        assert_eq!(restarts.is_empty(), named(&NO_RESTART), "{folder}");
        for (at, menu, restart) in restarts {
            let checked = game
                .session_mut()
                .run("menu.check", &json!({"id": menu}))
                .unwrap();
            assert_eq!(checked["ok"], json!(true), "{at}: {checked}");
            // Sent from a menu that opens by no condition, so none closes it before the press.
            game.session_mut().ui_open_menu("settings", None).unwrap();
            game.menu_op(&restart).unwrap();
            let then = game.take_restart().unwrap();
            game.restart_then(&then);
            if named(&TO_THE_START_MENU) {
                frames(&mut game, 10);
                assert_eq!(open_menu(&game).as_deref(), Some("start"), "{at}");
                continue;
            }
            for _ in 0..10 {
                assert_eq!(open_menu(&game), None, "{at}: a menu showed for a frame");
                frames(&mut game, 1);
            }
            assert!(game.session().is_playing(), "{at}");
            assert_eq!(state(&game), first, "{at}: not the game that Play begins");
            pressed += 1;
        }
    }
    assert!(pressed > 0);
}
