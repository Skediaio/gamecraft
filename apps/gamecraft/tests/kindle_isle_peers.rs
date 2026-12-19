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
//! judge's clock: `phase` 1) with nobody pressing Play. The relay there is bound in the test,
//! told the project's document; the second test runs the relay the README names,
//! `gamecraft-cli serve --relay --world examples/kindle-isle --net ADDR`, the folder both
//! windows open: it seats both windows (it refuses a peer of another world before the hello),
//! starts the session, and the peers check each other's hashes.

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
    // The first window hosts: its button starts the world at tick 0 and makes it seat 0.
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
    let mut guest = window(true);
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

/// Presses the button `id` of the start menu's screen `screen` as the person at the window
/// does: the button's `act` as `menus/start.json` says, with the relay's address where the
/// file ships `ws://127.0.0.1:7100/`.
fn press(game: &mut Game, screen: &str, id: &str, url: &str) {
    let MenuOp::Command {
        command,
        mut params,
        makes_move,
    } = start_button(screen, id)
    else {
        panic!("{id} is not a button that sends a command");
    };
    if let Some(map) = params.as_object_mut() {
        for key in ["relay", "url"] {
            if map.contains_key(key) {
                map.insert(key.to_owned(), json!(url));
            }
        }
    }
    game.menu_op(&MenuOp::Command {
        command,
        params,
        makes_move,
    })
    .unwrap_or_else(|e| panic!("{id}: {e}"));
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
/// the folder's world and the windows' must be one. It seats the windows that pressed *Host at
/// a relay* (the start screen) and *Join a relay* (the start screen's *Two seats on this
/// machine* screen has the same two buttons), starts the session, the round begins on both and
/// each peer checks the other's hashes. The windows' frames are paced at sixty a second of wall time, as
/// a window's are beside a relay that keeps its own clock: neither peer stands behind the
/// other, so no pace (`gamecraft-cli join --pace`) is needed here.
#[test]
fn a_relay_of_the_command_line_told_the_game_s_folder_seats_two_windows() {
    let game = std::fs::canonicalize(example()).expect("the example");
    let relay = Process::start(&game.display().to_string());
    let url = relay.url.clone();
    assert!(url.starts_with("ws://127.0.0.1:"), "{url}");

    let mut host = window(true);
    press(&mut host, "start", "host", &url);
    assert_eq!(
        host.net_role(),
        Some("peer"),
        "the host is a peer at the relay"
    );
    let mut guest = window(true);
    press(&mut guest, "two", "join", &url);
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
