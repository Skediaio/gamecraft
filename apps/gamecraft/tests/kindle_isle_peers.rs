//! Kindle Isle in two windows that are peers at a relay, without a GPU (`src/game/net.rs`,
//! `src/game/menu.rs`): the window's own code path stands in for two native windows on one
//! machine. Each opens the example's project on its start menu, and the menu's own buttons
//! make them peers: *Host at a relay* (`net.open`, seat 0) and *Join a relay* (`net.join`,
//! seat 1), read from `examples/kindle-isle/menus/start.json` as the window draws them.
//!
//! The oracles: the button starts the world at tick 0 and the window is a peer that plays,
//! with no menu over the wait for the other; while the relay has not said start nothing steps
//! and the start menu does not come back; each window plays the character its seat plays (the
//! first by id would be the other player's for seat 1); once both said hello the relay starts
//! the session, both step the same ticks, and the round begins by the world's own rules (the
//! judge's clock: `phase` 1) with nobody pressing Play.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::path::PathBuf;

use gamecraft::game::{Follows, Game, Start};
use gamecraft_net::Relay;
use gamecraft_project::menu::MenuOp;
use gamecraft_sim::DT;
use serde_json::{Value, json};

fn example() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/kindle-isle")
}

/// A window of Kindle Isle's project, on its start menu.
fn window() -> Game {
    let dir = std::fs::canonicalize(example()).expect("the example");
    Game::from_project(
        &dir,
        &Start {
            menu: true,
            ..Start::default()
        },
    )
    .expect("the window opens Kindle Isle")
}

/// What pressing the button `id` of the start menu's `screen` does, as `examples/kindle-isle/menus/start.json`
/// says: its `act` as the operation the window sends the host.
fn start_button(screen: &str, id: &str) -> MenuOp {
    let text = std::fs::read_to_string(example().join("menus/start.json")).expect("the start menu");
    let menu: Value = serde_json::from_str(&text).expect("the start menu is JSON");
    let mut items = menu["screens"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == screen)
        .unwrap_or_else(|| panic!("no screen {screen}"))["columns"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|column| column["items"].as_array().unwrap().iter())
        .chain(
            menu["screens"]
                .as_array()
                .unwrap()
                .iter()
                .find(|s| s["id"] == screen)
                .unwrap()["foot"]["items"]
                .as_array()
                .into_iter()
                .flatten(),
        );
    let act = items
        .find(|item| item["id"] == id)
        .unwrap_or_else(|| panic!("no button {id} on the {screen} screen"))["act"]
        .clone();
    assert_eq!(act["op"], "command", "{id}: {act}");
    MenuOp::Command {
        command: act["command"].as_str().unwrap().to_owned(),
        params: act["params"].clone(),
        makes_move: false,
    }
}

/// The value of a variable of the world the window shows.
fn var(game: &Game, name: &str) -> Value {
    let world = game.session().current_world();
    match world.vars.get(name) {
        Some(gamecraft_world::VarValue::Number(n)) => json!(n),
        Some(gamecraft_world::VarValue::Text(s)) => json!(s),
        _ => Value::Null,
    }
}

fn follows(game: &Game, name: &str) -> bool {
    matches!(&game.follows(), Follows::Character { name: followed, .. } if followed.as_str() == name)
}

#[test]
fn the_start_menus_buttons_make_two_windows_peers_at_a_relay_that_play_their_own_character() {
    let mut relay = Relay::bind("127.0.0.1:0", 2).expect("the relay binds");
    let url = relay.url();
    assert!(url.starts_with("ws://127.0.0.1:"), "{url}");

    // The first window hosts: its button starts the world at tick 0 and makes it seat 0.
    let mut host = window();
    assert!(host.at_start_menu());
    assert!(!host.session().is_playing());
    assert_eq!(host.net_role(), None);
    let MenuOp::Command {
        command, params, ..
    } = start_button("start", "host")
    else {
        panic!("a button's command")
    };
    assert_eq!(command, "net.open");
    assert_eq!(params["entities"], json!(["Liese"]));
    let params = json!({"relay": url, "peers": 2, "name": "Liese", "entities": ["Liese"]});
    host.menu_op(&MenuOp::Command {
        command,
        params,
        makes_move: false,
    })
    .expect("the button ran");
    assert_eq!(
        host.net_role(),
        Some("peer"),
        "the window is a peer at the relay"
    );
    assert!(
        !host.menu_open(),
        "the start menu closed to play in the session"
    );
    assert!(
        host.session().is_playing(),
        "the world plays from the moment it is a peer"
    );
    assert_eq!(host.session().live().map(|sim| sim.tick()), Some(0));
    assert!(follows(&host, "Liese"), "{:?}", host.follows());

    // Alone at the relay: nothing steps until the relay says start, and the start menu, whose
    // condition still holds, does not come back over the wait.
    let mut now = 0u64;
    for _ in 0..120 {
        now += 1;
        relay.pump(now);
        assert_eq!(
            host.frame(DT),
            0,
            "nothing steps before the relay says start"
        );
        assert!(
            !host.menu_open(),
            "the wait shows the world, not the start menu"
        );
        assert_eq!(var(&host, "phase"), 0.0);
    }
    assert!(
        relay.present().iter().any(|(_, name)| *name == "Liese"),
        "the relay knows the host: {:?}",
        relay.present()
    );

    // The second window joins at seat 1: the same start, and it plays Senne, the character
    // its seat plays, not the first by id.
    let mut guest = window();
    assert!(guest.at_start_menu());
    let MenuOp::Command { command, .. } = start_button("start", "join") else {
        panic!("a button's command")
    };
    assert_eq!(command, "net.join");
    guest
        .menu_op(&MenuOp::Command {
            command,
            params: json!({"url": url, "seat": 1, "peers": 2, "name": "Senne", "entities": ["Senne"]}),
            makes_move: false,
        })
        .expect("the button ran");
    assert_eq!(guest.net_role(), Some("peer"));
    assert!(!guest.menu_open());
    assert!(guest.session().is_playing());
    assert!(follows(&guest, "Senne"), "{:?}", guest.follows());

    // Both said hello: the relay starts the session, and both step the same ticks until the
    // round begins by the world's own rules.
    let mut began = None;
    for _ in 0..900 {
        now += 1;
        relay.pump(now);
        host.frame(DT);
        guest.frame(DT);
        if follows_began(&host, &guest) {
            began = Some(now);
            break;
        }
    }
    let began = began.unwrap_or_else(|| {
        panic!(
            "the round never began: host tick {:?}, guest tick {:?}, host {:?}",
            host.session().live().map(|sim| sim.tick()),
            guest.session().live().map(|sim| sim.tick()),
            var(&host, "phase")
        )
    });
    let _ = began;
    for _ in 0..120 {
        now += 1;
        relay.pump(now);
        host.frame(DT);
        guest.frame(DT);
    }
    assert_eq!(
        var(&host, "phase"),
        1.0,
        "the judge's clock began the round on the host"
    );
    assert_eq!(var(&guest, "phase"), 1.0, "and on the guest");
    assert_eq!(
        host.session().live().map(|sim| sim.tick()),
        guest.session().live().map(|sim| sim.tick()),
        "both peers are on the same tick"
    );
    assert!(host.session().live().is_some_and(|sim| sim.tick() > 120));
    let state = host
        .control(
            &json!({"id": 1, "method": "engine.execute", "params": {"command": "net.state", "params": {}}})
                .to_string(),
        )
        .expect("net.state answers");
    let state: Value = serde_json::from_str(&state).expect("JSON");
    assert!(
        state["result"]["hash_matched"]
            .as_u64()
            .is_some_and(|n| n > 0),
        "the peers checked each other's hashes: {state}"
    );
}

fn follows_began(host: &Game, guest: &Game) -> bool {
    var(host, "phase") == 1.0 && var(guest, "phase") == 1.0
}
