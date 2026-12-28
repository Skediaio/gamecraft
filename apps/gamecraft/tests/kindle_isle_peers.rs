//! Kindle Isle in two windows that are peers at a relay, without a GPU (`src/game/net.rs`,
//! `src/game/menu.rs`): the window's own code path stands in for two native windows on one
//! machine. Each opens the example's project on its start menu, and the menu's own buttons
//! make them peers: *Host a game* and *Join a game* open the start menu's `host` and `join`
//! screens, where the name and the relay's address are typed in text fields (both screens
//! since 2026-12-20), and the button of each screen runs `net.open` (seat 0) and `net.join`
//! (seat 1) with what the fields hold, read from `examples/kindle-isle/menus/start.json` as the
//! window sends them.
//!
//! The oracles: the button starts the world at tick 0 and the window is a peer that plays,
//! with no menu over the wait for the other; while the relay has not said start nothing steps
//! and the start menu does not come back; each window plays the character its seat plays (the
//! first by id would be the other player's for seat 1); the relay knows each peer by the name
//! typed in its field; once both said hello the relay starts the session, both step the same
//! ticks (not on the same frame: the session's pace lets a peer lead the other by a few
//! ticks), and the round begins by the world's own rules (the judge's clock: `phase` 1) with
//! nobody pressing Play. The relay there is bound in the test, told the project's document;
//! the second test runs the relay the README names, `gamecraft-cli serve --relay --world
//! examples/kindle-isle --net ADDR`, the folder both windows open: the host and the joiner
//! type its address into the field of their screen; it seats both windows (it refuses a peer of
//! another world before the hello), starts the session, and the peers check each other's
//! hashes. A name left empty and a relay nobody runs are refused naming them, and the screen
//! stays.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gamecraft::game::{Follows, Game, Start};
use gamecraft_engine::controls::Input;
use gamecraft_net::Relay;
use gamecraft_project::menu::MenuOp;
use gamecraft_sim::DT;
use serde_json::{Value, json};

fn example() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/kindle-isle")
}

/// A window of Kindle Isle's project: on its start menu, or playing from tick 0 as a page
/// opened with `?relay=` is (`--play`).
fn window(menu: bool) -> Game {
    let dir = std::fs::canonicalize(example()).expect("the example");
    Game::from_project(
        &dir,
        &Start {
            menu,
            ..Start::default()
        },
    )
    .expect("the window opens Kindle Isle")
}

/// The `act` of the button `id` of the screen `screen` of `examples/kindle-isle/menus/start.json`,
/// as the window sends it to the host: the operation the file gives the button.
fn act(screen: &str, id: &str) -> Value {
    let text = std::fs::read_to_string(example().join("menus/start.json")).expect("the start menu");
    let menu: Value = serde_json::from_str(&text).expect("the start menu is JSON");
    let shown = menu["screens"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == screen)
        .unwrap_or_else(|| panic!("no screen {screen}"));
    let items = || {
        shown["columns"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|column| column["items"].as_array().unwrap().iter())
            .chain(shown["foot"]["items"].as_array().into_iter().flatten())
    };
    items()
        .find(|item| item["id"] == id)
        .unwrap_or_else(|| panic!("no button {id} on the {screen} screen"))["act"]
        .clone()
}

/// Presses the button `id` of the screen `screen` as the person at the window does: the
/// button's `act` as `menus/start.json` says, as `ui.act` to the host. Nothing of it is
/// replaced: a bind takes what the field of the open screen holds, so a test's relay, on a
/// port of its own, is typed into the field for the relay's address first ([`type_into`]).
/// The answer is `ui.act`'s.
fn press(game: &mut Game, screen: &str, id: &str) -> Value {
    let act = act(screen, id);
    let op = MenuOp::from_params(act.as_object().expect("a button's act is an object"))
        .expect("the act is an operation");
    game.menu_op(&op)
        .unwrap_or_else(|e| panic!("{id} on the {screen} screen: {e}"))
}

/// The text the field `id` of the open screen holds: the default of its file, or what was typed.
fn field(game: &Game, id: &str) -> String {
    game.session()
        .menu_field_value(id)
        .unwrap_or_else(|| panic!("no text field {id} on the open screen"))
}

/// Types `text` into the field `id` of the open screen as a person does: a click on its row
/// focuses it, Backspace erases what is there, character by character, and each character of
/// `text` goes in as the window sends it (`ui.act` with `type`, the whole value).
fn type_into(game: &mut Game, id: &str, text: &str) {
    let _ = game.menu_frame(1280, 720);
    let placed = game.menu_placed().expect("the menu is open");
    let row = placed.row(id).unwrap_or_else(|| panic!("no row {id}")).area;
    let answer = game
        .menu_click(at(row.centre()))
        .expect("the menu took the click")
        .expect("the field is focused");
    assert_eq!(answer["focus"], json!(id), "{answer}");
    assert_eq!(
        answer["sent"],
        json!([]),
        "nothing is sent for a focus: {answer}"
    );
    assert!(game.menu_typing(), "the keys go to the field");
    for _ in 0..field(game, id).chars().count() {
        game.input(Input::Backspace, true);
        game.input(Input::Backspace, false);
    }
    assert_eq!(field(game, id), "", "Backspace erased the field");
    for c in text.chars() {
        game.text(&c.to_string());
    }
    assert_eq!(field(game, id), text, "what was typed is the field's");
}

/// A point of the laid-out menu, in the window's pixels.
fn at(p: [f32; 2]) -> [f64; 2] {
    [f64::from(p[0]), f64::from(p[1])]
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

/// The tick the world of the window `game` stands on.
fn tick(game: &Game) -> u64 {
    game.session().live().map_or(u64::MAX, |sim| sim.tick())
}

/// The state hash of the tick the world of the window `game` stands on.
fn hash(game: &Game) -> String {
    game.session().live().map_or_else(
        || String::from("none"),
        |sim| format!("{:016x}", sim.state_hash()),
    )
}

/// The session's pace in ticks (`net.open {pace}`, 2 by default): a peer may stand that far
/// ahead of another, as it takes the other to stand ([`frame_both_paced`]).
fn pace(game: &mut Game) -> u64 {
    let state = net_state(game);
    state["pace_ticks"]
        .as_u64()
        .unwrap_or_else(|| panic!("no pace in net.state: {state}"))
}

/// The frames the peer that stands behind gets to reach the other's tick, and both to have
/// that tick confirmed: a lead is the pace and the credit for a packet's travel, a few ticks.
const SETTLE_FRAMES: u64 = 60;

/// One frame of both windows at the relay, the relay pumped, with what the pace promises
/// checked on the way. The ticks the two stand on are not promised to be one at a frame: the
/// pace lets a peer lead the other by up to its ticks for as long as both step a tick a frame
/// (`Rollback::pacing_for`: a frame steps nothing while this peer stands *more than* the pace
/// ahead), and where it takes the other to stand is the other's packet and what it stepped
/// since that packet travelled (`Rollback::stood`), so a packet that comes sooner than its
/// foreruns leaves the other a tick further ahead than it stands. What is promised: a window
/// that stepped a tick takes the other for no more than the pace behind it (before the other
/// saw this one's clock, `seen`, no round trip is measured and the pace does not hold). Said
/// back: how many ticks the one ahead stands ahead of the other.
fn frame_both_paced(
    host: &mut Game,
    guest: &mut Game,
    relay: &mut Relay,
    now: &mut u64,
    pace: u64,
) -> u64 {
    let (host_was, guest_was) = (tick(host), tick(guest));
    *now += 1;
    relay.pump(*now);
    host.frame(DT);
    guest.frame(DT);
    for (who, game, was, other) in [
        ("host", &mut *host, host_was, 1_usize),
        ("guest", &mut *guest, guest_was, 0),
    ] {
        if tick(game) <= was {
            continue;
        }
        let state = net_state(game);
        let link = &state["links"][other];
        // Before the other's packet said it saw this one's clock (`seen`) there is no round
        // trip: the pace does not hold, and nothing is asked.
        if !link["seen"].is_number() {
            continue;
        }
        let Some(stood) = link["stood"].as_u64() else {
            continue;
        };
        let lead = tick(game).saturating_sub(stood);
        assert!(
            lead <= pace,
            "{who} stepped to tick {} with the other taken {lead} ticks behind, at tick {stood}: more than the pace {pace}. {state}",
            tick(game)
        );
    }
    tick(host).abs_diff(tick(guest))
}

#[test]
fn the_start_menus_buttons_make_two_windows_peers_at_a_relay_that_play_their_own_character() {
    // The first window hosts: on the start screen *Host a game* opens the host screen, where
    // the name is typed; its button starts the world at tick 0 and makes it seat 0, known at
    // the relay by the name typed.
    let mut host = window(true);
    assert!(host.at_start_menu());
    // The relay is told the world the windows open, the document of the project as the window
    // opens it (`serve --relay --world WORLD`, main since 2026-12-19): it refuses a peer of
    // another world before it seats it, so its fingerprint is the one both windows promise.
    let mut relay =
        Relay::bind("127.0.0.1:0", 2, host.session().document()).expect("the relay binds");
    let url = relay.url();
    assert!(url.starts_with("ws://127.0.0.1:"), "{url}");
    assert!(!host.session().is_playing());
    assert_eq!(host.net_role(), None);
    assert_eq!(
        act("start", "host"),
        json!({"op": "open", "menu": "start", "screen": "host"})
    );
    press(&mut host, "start", "host");
    assert_eq!(host.session().open_menu(), Some(("start", "host")));
    assert!(
        host.at_start_menu(),
        "a screen of the start menu is the start menu"
    );
    assert_eq!(field(&host, "name"), "Liese", "the file's default");
    assert!(
        !host.session().is_playing(),
        "opening the screen starts nothing"
    );
    // Typed over: the click focuses the field, the keys are the field's, and Enter leaves it.
    type_into(&mut host, "name", "Raven");
    assert!(host.menu_typing());
    assert_eq!(
        host.input(Input::KeyE, true),
        None,
        "the field takes the key that would take a lantern"
    );
    host.input(Input::KeyE, false);
    host.input(Input::Enter, true);
    host.input(Input::Enter, false);
    assert_eq!(host.menu_focus(), None, "Enter leaves the field");
    assert!(host.menu_open(), "and keeps the screen");
    assert_eq!(field(&host, "name"), "Raven");
    // The relay's address is typed on this screen too: the file ships
    // `ws://127.0.0.1:7100/`, and this relay listens on a port of its own.
    assert_eq!(
        field(&host, "address"),
        "ws://127.0.0.1:7100/",
        "as shipped"
    );
    type_into(&mut host, "address", &url);
    let pressed = press(&mut host, "host", "host");
    assert_eq!(pressed["sent"][0]["command"], "net.open", "{pressed}");
    assert_eq!(pressed["sent"][0]["params"]["name"], "Raven", "{pressed}");
    assert_eq!(pressed["sent"][0]["params"]["relay"], url, "{pressed}");
    assert_eq!(pressed["sent"][0]["params"]["entities"], json!(["Liese"]));
    assert_eq!(pressed["refusal"], Value::Null, "{pressed}");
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
        relay.present().iter().any(|(_, name)| *name == "Raven"),
        "the relay knows the host by the name typed in the field: {:?}",
        relay.present()
    );

    // The second window joins at seat 1: on the start screen *Join a game* opens the join
    // screen, where the joiner types the relay's address (this one's, not the shipped one)
    // and a name; its button makes it a peer, and it plays Senne, the character its seat
    // plays, not the first by id.
    let mut guest = window(true);
    assert!(guest.at_start_menu());
    assert_eq!(
        act("start", "join"),
        json!({"op": "open", "menu": "start", "screen": "join"})
    );
    press(&mut guest, "start", "join");
    assert_eq!(guest.session().open_menu(), Some(("start", "join")));
    assert_eq!(field(&guest, "name"), "Senne");
    assert_eq!(
        field(&guest, "address"),
        "ws://127.0.0.1:7100/",
        "as shipped"
    );
    type_into(&mut guest, "address", &url);
    type_into(&mut guest, "name", "Sander");
    let pressed = press(&mut guest, "join", "join");
    assert_eq!(pressed["sent"][0]["command"], "net.join", "{pressed}");
    assert_eq!(pressed["sent"][0]["params"]["url"], url, "{pressed}");
    assert_eq!(pressed["sent"][0]["params"]["name"], "Sander", "{pressed}");
    assert_eq!(pressed["sent"][0]["params"]["seat"], 1, "{pressed}");
    assert_eq!(pressed["refusal"], Value::Null, "{pressed}");
    assert_eq!(guest.net_role(), Some("peer"));
    assert!(!guest.menu_open());
    assert!(guest.session().is_playing());
    assert!(follows(&guest, "Senne"), "{:?}", guest.follows());

    // Both said hello: the relay reads them at its pumps, seats the joiner by the name typed
    // and starts the session, and both step the same ticks until the round begins by the
    // world's own rules.
    let mut began = None;
    let mut seated = false;
    for _ in 0..900 {
        now += 1;
        relay.pump(now);
        if relay.present().len() == 2 && !seated {
            seated = relay
                .present()
                .iter()
                .any(|(seat, name)| *seat == 1 && *name == "Sander");
        }
        host.frame(DT);
        guest.frame(DT);
        if follows_began(&host, &guest) {
            began = Some(now);
            break;
        }
    }
    assert!(
        seated,
        "the relay seats the joiner by the name typed: {:?}",
        relay.present()
    );
    let began = began.unwrap_or_else(|| {
        panic!(
            "the round never began: host tick {:?}, guest tick {:?}, host {:?}",
            host.session().live().map(|sim| sim.tick()),
            guest.session().live().map(|sim| sim.tick()),
            var(&host, "phase")
        )
    });
    let _ = began;
    // A second more, both framed alike, with the pace kept ([`frame_both_paced`]). The ticks
    // the two stand on are not one at a given frame: until 2026-12-22 this compared them
    // here, and on a slow runner, whose scheduler hands a packet over a frame late, they
    // stood one apart (231 and 232), which the pace allows.
    let pace = pace(&mut host);
    let mut most_lead = 0;
    for _ in 0..120 {
        most_lead = most_lead.max(frame_both_paced(
            &mut host, &mut guest, &mut relay, &mut now, pace,
        ));
    }
    assert!(
        tick(&host) > 120 && tick(&guest) > 120,
        "both played on: host tick {}, guest tick {}",
        tick(&host),
        tick(&guest)
    );
    assert_eq!(
        var(&host, "phase"),
        1.0,
        "the judge's clock began the round on the host"
    );
    assert_eq!(var(&guest, "phase"), 1.0, "and on the guest");
    // Both stand on one tick with one hash: the one behind is framed on its own, the relay
    // pumped, until it reaches the other. Framing both would not do it: each steps a tick a
    // frame once the other is within the pace, and a lead stays.
    let mut together = None;
    for _ in 0..SETTLE_FRAMES {
        if tick(&host) == tick(&guest) {
            together = Some(tick(&host));
            break;
        }
        now += 1;
        relay.pump(now);
        if tick(&host) < tick(&guest) {
            host.frame(DT);
        } else {
            guest.frame(DT);
        }
    }
    let together = together.unwrap_or_else(|| {
        panic!(
            "the peer behind did not reach the other in {SETTLE_FRAMES} frames: host tick {}, guest tick {}",
            tick(&host),
            tick(&guest)
        )
    });
    assert_eq!(
        hash(&host),
        hash(&guest),
        "both stand on tick {together} (the most they stood apart on the way: {most_lead})"
    );
    // And the engine's own oracle of that tick: both framed until each told the other its
    // hash of it and the other's matched.
    let mut confirmed = false;
    for _ in 0..SETTLE_FRAMES {
        now += 1;
        relay.pump(now);
        host.frame(DT);
        guest.frame(DT);
        let (host_state, guest_state) = (net_state(&mut host), net_state(&mut guest));
        let said = |state: &Value| {
            state["confirmed_tick"]
                .as_u64()
                .is_some_and(|at| at >= together)
        };
        if said(&host_state) && said(&guest_state) {
            confirmed = true;
            break;
        }
    }
    assert!(
        confirmed,
        "tick {together} was not confirmed on both in {SETTLE_FRAMES} frames: host {:?}, guest {:?}",
        net_state(&mut host)["confirmed_tick"],
        net_state(&mut guest)["confirmed_tick"]
    );
    for who in ["host", "guest"] {
        let state = net_state(if who == "host" { &mut host } else { &mut guest });
        assert_eq!(state["desync"], Value::Null, "{who}: {state}");
        assert!(
            state["hash_matched"].as_u64().is_some_and(|n| n > 0),
            "{who} checked the other's hashes: {state}"
        );
    }

    // The guest drops out (net.leave: the world goes on here as it stands), opens the menu
    // (Escape does) and comes back with the *Join again* button on the join screen: it names
    // no address and no seat, and the window knows both, and the token of its welcome. The
    // world played ticks meanwhile, so the button starts it over from tick 0 first.
    let line = json!({"id": 1, "method": "engine.execute", "params": {"command": "net.leave", "params": {}}})
        .to_string();
    let reply: Value =
        serde_json::from_str(&guest.control(&line).expect("net.leave answers")).expect("JSON");
    assert_eq!(reply["ok"], json!(true), "{reply}");
    for _ in 0..40 {
        now += 1;
        relay.pump(now);
        host.frame(DT);
        guest.frame(DT);
    }
    assert_eq!(guest.net_role(), None, "the guest left the session");
    assert!(
        guest.session().is_playing() && guest.session().live().is_some_and(|sim| sim.tick() > 0),
        "the world goes on here as it stands"
    );
    guest
        .session_mut()
        .ui_open_menu("start", Some("join"))
        .expect("the menu opens on its join screen");
    assert_eq!(guest.session().open_menu(), Some(("start", "join")));
    type_into(&mut guest, "name", "Sander");
    let pressed = press(&mut guest, "join", "join_again");
    assert_eq!(pressed["sent"][0]["command"], "net.join", "{pressed}");
    assert!(
        pressed["sent"][0]["params"].get("url").is_none()
            && pressed["sent"][0]["params"].get("seat").is_none(),
        "the button names neither: {pressed}"
    );
    assert_eq!(pressed["refusal"], Value::Null, "{pressed}");
    assert_eq!(guest.net_role(), Some("peer"));
    assert!(!guest.menu_open());
    let mut back = false;
    for _ in 0..SETTLE_FRAMES {
        now += 1;
        relay.pump(now);
        host.frame(DT);
        guest.frame(DT);
        let state = net_state(&mut guest);
        assert!(
            state["phase"] != "refused" && state["phase"] != "failed",
            "the returning guest was refused: {state}"
        );
        if state["phase"] == "running" && tick(&guest) >= 20 {
            back = true;
            break;
        }
    }
    assert!(
        back,
        "the guest never played again: {:?}",
        net_state(&mut guest)
    );
    let state = net_state(&mut guest);
    assert_eq!(state["seat"], json!(1), "back on its seat: {state}");
    assert_eq!(
        relay.state_json()["peers"][1]["held"]["takings"],
        json!(2),
        "the seat was taken again by its holder: {}",
        relay.state_json()
    );
    for who in ["host", "guest"] {
        let state = net_state(if who == "host" { &mut host } else { &mut guest });
        assert_eq!(
            state["desync"],
            Value::Null,
            "{who} after the return: {state}"
        );
    }
}

fn follows_began(host: &Game, guest: &Game) -> bool {
    var(host, "phase") == 1.0 && var(guest, "phase") == 1.0
}

/// The Host screen asks the relay's address too (2026-12-20, after the names): its `act` binds
/// `net.open`'s `relay` to the screen's field `address`, as the Join screen binds `net.join`'s
/// `url`, so the host types it as the joiner does and the window overrides nothing. An address
/// nobody listens at is refused naming it, before anything opens, and the screen stays with
/// what was typed in its field; the relay's own address, typed over it, makes the window seat 0
/// of the session, and the relay knows the host by the name in the other field.
#[test]
fn the_host_types_the_relay_s_address_and_net_open_gets_it() {
    let mut host = window(true);
    let mut relay =
        Relay::bind("127.0.0.1:0", 2, host.session().document()).expect("the relay binds");
    let url = relay.url();
    press(&mut host, "start", "host");
    assert_eq!(host.session().open_menu(), Some(("start", "host")));
    assert_eq!(
        act("host", "host")["params"]["relay"],
        json!({"bind": "field.address"}),
        "the button reads the screen's field"
    );
    assert_eq!(
        field(&host, "address"),
        "ws://127.0.0.1:7100/",
        "the file's default"
    );
    assert_eq!(field(&host, "name"), "Liese", "the other field's default");

    // A relay at an address nobody listens at: a port that was bound a moment ago and is free.
    let unused = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
    let port = unused.local_addr().expect("the address").port();
    drop(unused);
    let dead = format!("ws://127.0.0.1:{port}/");
    type_into(&mut host, "address", &dead);
    assert_eq!(field(&host, "name"), "Liese", "the name is its own field");
    let pressed = press(&mut host, "host", "host");
    assert_eq!(pressed["sent"][0]["command"], "net.open", "{pressed}");
    assert_eq!(pressed["sent"][0]["params"]["relay"], dead, "{pressed}");
    assert_eq!(pressed["sent"][0]["ok"], false, "{pressed}");
    let said = pressed["refusal"]
        .as_str()
        .unwrap_or_else(|| panic!("no refusal shown: {pressed}"))
        .to_owned();
    assert!(
        said.contains(&dead) && said.contains("relay"),
        "the refusal names the address: {said}"
    );
    assert_eq!(
        host.session().open_menu(),
        Some(("start", "host")),
        "the screen stays"
    );
    assert_eq!(field(&host, "address"), dead, "with what was typed");
    assert_eq!(host.net_role(), None, "no peer");
    assert!(
        !host.session().is_playing(),
        "nothing plays behind the screen"
    );
    assert!(relay.present().is_empty(), "the relay knows nobody");

    // The relay's address, typed over the dead one: the command gets it and the window is a
    // peer, seat 0, and the relay knows it by the name of the other field.
    type_into(&mut host, "address", &url);
    let pressed = press(&mut host, "host", "host");
    assert_eq!(pressed["sent"][0]["params"]["relay"], url, "{pressed}");
    assert_eq!(pressed["sent"][0]["params"]["name"], "Liese", "{pressed}");
    assert_eq!(pressed["refusal"], Value::Null, "{pressed}");
    assert_eq!(host.net_role(), Some("peer"));
    assert!(
        !host.menu_open(),
        "the start menu closed to play in the session"
    );
    let mut now = 0u64;
    for _ in 0..120 {
        now += 1;
        relay.pump(now);
        host.frame(DT);
    }
    assert!(
        relay
            .present()
            .iter()
            .any(|(seat, name)| *seat == 0 && *name == "Liese"),
        "the relay knows the host by its name: {:?}",
        relay.present()
    );
}

/// `gamecraft-cli`, built beside the window's own binary (`cargo test --workspace` builds it
/// for the command line's tests; alone, `cargo build --locked -p gamecraft-cli` first), or
/// where `GAMECRAFT_CLI` said at compile time (`tests/relay_page.rs` does the same).
fn cli() -> PathBuf {
    if let Some(cli) = option_env!("GAMECRAFT_CLI") {
        return PathBuf::from(cli);
    }
    let cli = PathBuf::from(env!("CARGO_BIN_EXE_gamecraft"))
        .parent()
        .expect("the folder of the window's binary")
        .join("gamecraft-cli");
    assert!(
        cli.is_file(),
        "`{}` is not there: build the command line first (`cargo build --locked -p \
         gamecraft-cli`)",
        cli.display()
    );
    cli
}

/// What the relay said on its standard error, drained on its own thread (a pipe nobody reads
/// would end the process on its next line).
#[derive(Clone)]
struct Log(Arc<Mutex<String>>);

impl Log {
    fn drain(stderr: impl Read + Send + 'static) -> Log {
        let text = Arc::new(Mutex::new(String::new()));
        let kept = Arc::clone(&text);
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stderr);
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|n| n > 0) {
                kept.lock().unwrap().push_str(&line);
                line.clear();
            }
        });
        Log(text)
    }

    fn text(&self) -> String {
        self.0.lock().unwrap().clone()
    }
}

/// A relay of the command line (`gamecraft-cli serve --relay --world WORLD`), and what it says.
struct Process {
    child: Child,
    url: String,
    log: Log,
}

impl Process {
    /// Starts the relay for the world `world` on any free port, and reads its address.
    fn start(world: &str) -> Process {
        let mut child = Command::new(cli())
            .args(["serve", "--relay", "--world", world, "--net", "127.0.0.1:0"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut errors = BufReader::new(child.stderr.take().unwrap());
        let mut line = String::new();
        errors.read_line(&mut line).unwrap();
        let url = line
            .split_whitespace()
            .find(|word| word.starts_with("ws://"))
            .unwrap_or_else(|| panic!("no address in `{line}`"))
            .to_string();
        let log = Log::drain(errors);
        Process { child, url, log }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The window's `net.state`.
fn net_state(game: &mut Game) -> Value {
    let state = game
        .control(
            &json!({"id": 1, "method": "engine.execute", "params": {"command": "net.state", "params": {}}})
                .to_string(),
        )
        .expect("net.state answers");
    let state: Value = serde_json::from_str(&state).expect("JSON");
    state["result"].clone()
}

/// The README's two seats on one machine: a relay of the command line, told with `--world` the
/// folder both windows open. The relay refuses a peer of another world before it seats it, so
/// the folder's world and the windows' must be one. It seats the window that pressed *Host a
/// game* on the start screen and *Host the game* on the host screen (the default name, Liese)
/// and the one that went *Two seats on this machine* → *Join a game* and pressed *Join the
/// game* on the join screen, each with this relay's address typed into the field of its screen
/// (the default names, Liese and Senne), starts the session, the round begins on both and each
/// peer checks the other's hashes. The windows' frames are paced at sixty a second of wall
/// time, as a window's are beside a relay that keeps its own clock: neither peer stands behind
/// the other, so no pace (`gamecraft-cli join --pace`) is needed here.
#[test]
fn a_relay_of_the_command_line_told_the_game_s_folder_seats_two_windows() {
    let game = std::fs::canonicalize(example()).expect("the example");
    let relay = Process::start(&game.display().to_string());
    let url = relay.url.clone();
    assert!(url.starts_with("ws://127.0.0.1:"), "{url}");

    // The host keeps the default name on the host screen and types this relay's address into
    // its field; the guest goes through *Two seats on this machine* to the join screen and
    // types this relay's address into its field too.
    // Both windows are open before either connects: a peer says its hello on its next frame, and
    // the relay waits five seconds for it, which opening a window may take on a busy machine.
    let mut host = window(true);
    let mut guest = window(true);
    press(&mut host, "start", "host");
    type_into(&mut host, "address", &url);
    press(&mut host, "host", "host");
    assert_eq!(
        host.net_role(),
        Some("peer"),
        "the host is a peer at the relay"
    );
    press(&mut guest, "start", "two");
    assert_eq!(guest.session().open_menu(), Some(("start", "two")));
    press(&mut guest, "two", "join");
    assert_eq!(guest.session().open_menu(), Some(("start", "join")));
    type_into(&mut guest, "address", &url);
    press(&mut guest, "join", "join");
    assert_eq!(
        guest.net_role(),
        Some("peer"),
        "the guest is a peer at the relay"
    );

    // Sixty frames a second until the round began on both and a second more went by.
    let started = Instant::now();
    let (mut frame, mut began) = (0_u64, None);
    while started.elapsed() < Duration::from_secs(40) {
        let due = started + Duration::from_micros(frame * 1_000_000 / 60);
        if let Some(wait) = due.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
        host.frame(DT);
        guest.frame(DT);
        frame += 1;
        if began.is_none() && follows_began(&host, &guest) {
            began = Some(frame);
        }
        if let Some(at) = began
            && frame >= at + 60
        {
            break;
        }
    }
    let log = relay.log.text();
    began.unwrap_or_else(|| {
        panic!(
            "the round never began: host tick {:?}, guest tick {:?}, host {:?}, guest {:?}\n{log}",
            host.session().live().map(|sim| sim.tick()),
            guest.session().live().map(|sim| sim.tick()),
            net_state(&mut host),
            net_state(&mut guest),
        )
    });
    for (who, game) in [("host", &mut host), ("guest", &mut guest)] {
        let state = net_state(game);
        assert_eq!(state["phase"], "running", "{who}: {state}");
        assert_eq!(state["desync"], Value::Null, "{who}: {state}");
        assert!(
            state["hash_matched"].as_u64().is_some_and(|n| n > 0),
            "{who} checked the other's hashes: {state}"
        );
    }
    assert!(log.contains("Peer 0 (`Liese`) is seated"), "{log}");
    assert!(log.contains("Peer 1 (`Senne`) is seated"), "{log}");
    assert!(log.contains("The session starts with peers 0, 1"), "{log}");
    assert!(!log.contains("was refused"), "{log}");
}

/// What the host screen says when it cannot host (2026-12-20): a name left empty is refused
/// by `net.open` naming `name`, before anything opens (the relay knows nobody), and a relay
/// nobody runs is named with its address, typed into the field of the screen (the window dials
/// it, natively, and the connection is refused at once). Each refusal is the menu's, to show
/// under the screen, and the screen stays: the window is no peer and the start menu is still
/// the one open.
#[test]
fn a_blank_name_and_a_relay_nobody_runs_are_refused_naming_them_and_the_screen_stays() {
    let mut host = window(true);
    let relay = Relay::bind("127.0.0.1:0", 2, host.session().document()).expect("the relay binds");
    let url = relay.url();
    press(&mut host, "start", "host");
    // This relay's address is the field's, typed as the joiner types it.
    type_into(&mut host, "address", &url);
    type_into(&mut host, "name", "");
    assert_eq!(field(&host, "name"), "");
    let pressed = press(&mut host, "host", "host");
    assert_eq!(pressed["sent"][0]["command"], "net.open", "{pressed}");
    assert_eq!(pressed["sent"][0]["params"]["name"], "", "{pressed}");
    assert_eq!(pressed["sent"][0]["params"]["relay"], url, "{pressed}");
    assert_eq!(pressed["sent"][0]["ok"], false, "{pressed}");
    let refusal = |pressed: &Value| {
        pressed["refusal"]
            .as_str()
            .unwrap_or_else(|| panic!("no refusal shown: {pressed}"))
            .to_owned()
    };
    let said = refusal(&pressed);
    assert!(
        said.contains("`name`") && said.contains("1 to 64"),
        "the refusal names the parameter: {said}"
    );
    assert_eq!(
        host.session().open_menu(),
        Some(("start", "host")),
        "the screen stays"
    );
    assert_eq!(host.net_role(), None, "no peer");
    assert!(relay.present().is_empty(), "the relay knows nobody");
    // A relay at an address nobody listens at: a port that was bound a moment ago and is free.
    let unused = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
    let port = unused.local_addr().expect("the address").port();
    drop(unused);
    let dead = format!("ws://127.0.0.1:{port}/");
    type_into(&mut host, "name", "Raven");
    type_into(&mut host, "address", &dead);
    let pressed = press(&mut host, "host", "host");
    assert_eq!(pressed["sent"][0]["ok"], false, "{pressed}");
    let said = refusal(&pressed);
    assert!(
        said.contains(&dead) && said.contains("relay"),
        "the refusal names the address: {said}"
    );
    assert_eq!(host.session().open_menu(), Some(("start", "host")));
    assert_eq!(host.net_role(), None, "still no peer");
    assert!(host.menu_open() && host.at_start_menu());
}

/// A window that joins the way a page does (`Game::join_peers`, the page's `?relay=`): the
/// same `PeerSession` over a `Transport`, made by the window's own code and not by a button.
/// The page plays from the start, the start menu open by its condition while it is alone; the
/// join closes it, the window plays its seat's character, and while it waits for the relay's
/// start nothing steps and the world is shown: the start menu, whose condition still holds,
/// does not come back over the wait. A page is a peer's end since 2026-12-19, so this code is
/// every target's; natively the same test covers it for both.
#[test]
fn a_window_that_joins_as_a_page_does_waits_for_the_relay_with_the_world_shown() {
    let mut page = window(false);
    assert!(
        page.session().is_playing(),
        "a page opened with ?relay= plays from the start and joins once its frames run steady"
    );
    page.frame(DT);
    assert!(
        page.menu_open(),
        "the start menu opened by its condition while the page is alone"
    );
    assert_eq!(
        page.session().live().map(|sim| sim.tick()),
        Some(0),
        "a start menu that waits for Play keeps the world at tick 0"
    );
    let mut relay =
        Relay::bind("127.0.0.1:0", 2, page.session().document()).expect("the relay binds");
    page.join_peers(&relay.url(), 1, 2, "Senne")
        .expect("the window joins the session of peers");
    assert_eq!(page.net_role(), Some("peer"));
    assert_eq!(
        page.session().live().map(|sim| sim.tick()),
        Some(0),
        "every peer starts from tick 0 of the same world"
    );
    assert!(
        !page.menu_open(),
        "the start menu closed to play in the session"
    );
    assert!(
        follows(&page, "Senne"),
        "it plays its seat's character: {:?}",
        page.follows()
    );
    let mut now = 0u64;
    for _ in 0..120 {
        now += 1;
        relay.pump(now);
        assert_eq!(
            page.frame(DT),
            0,
            "nothing steps before the relay says start"
        );
        assert!(
            !page.menu_open(),
            "the wait shows the world, not the start menu"
        );
    }
    assert!(
        relay.present().iter().any(|(_, name)| *name == "Senne"),
        "the relay knows the joiner: {:?}",
        relay.present()
    );
}
