//! A late joiner of a Kindle Isle round reaches the opener's hash (`src/game/net.rs`,
//! `gamecraft_engine::rollback`, 2026-12-21): the first window hosts the session alone at a
//! relay and goes on, the second joins the running round late, and the records of the
//! confirmed ticks are replayed to the opener's hash, as they are on the walkers world
//! (`tests/peer_warning.rs`). The judge's scripts run every sixth tick and change the world
//! (`var.set` of the clock, a lantern spawned, a brazier lit), and the replay stepped its
//! ticks from outside any command, where the gate of a session of peers refused every world
//! command a script emitted: the joiner stood on another hash from the first tick a script
//! was due (tick 6) while the ticks before it matched. The replay's ticks now step as a
//! step's do.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft::game::{Game, Start};
use gamecraft_net::Relay;
use gamecraft_sim::DT;
use serde_json::{Value, json};
use std::path::PathBuf;

/// The ticks the opener plays alone before the joiner comes: five of the judge's ticks.
const ALONE_TO: u64 = 31;
/// The ticks both play to together: past the start of the round (tick 120) and the first
/// lantern (tick 240).
const TOGETHER_TO: u64 = 260;
/// The frames both get over [`TOGETHER_TO`] to reach it each, and then to stand on one tick:
/// a peer may stand the session's pace and a packet's travel ahead of the other, a few ticks.
const SETTLE_FRAMES: u64 = 60;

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

fn tick(game: &Game) -> u64 {
    game.session().live().map_or(u64::MAX, |sim| sim.tick())
}

fn hash(game: &Game) -> String {
    game.session().live().map_or_else(
        || String::from("none"),
        |sim| format!("{:016x}", sim.state_hash()),
    )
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

/// Whether the world the window shows has an entity named `name`.
fn has(game: &Game, name: &str) -> bool {
    game.session().current_world().find(name).is_ok()
}

/// The session's pace in ticks (`net.open {pace}`, 2 by default): a peer may stand that far
/// ahead of another, as it takes the other to stand ([`kept_the_pace`]).
fn pace_of(game: &mut Game) -> u64 {
    let state = net_state(game);
    state["pace_ticks"]
        .as_u64()
        .unwrap_or_else(|| panic!("no pace in net.state: {state}"))
}

/// A window that stepped a tick since `was` takes the other (seat `other`) for no more than
/// the session's pace behind it: where it takes the other to stand is `net.state`'s `stood`,
/// the other's packet and what it stepped since that packet travelled, and a frame steps
/// nothing while this peer stands *more than* the pace ahead (`Rollback::pacing_for`). The
/// ticks the two stand on are not promised to be one at a frame: the pace lets a peer lead
/// the other by up to its ticks for as long as both step a tick a frame. Before the other's
/// packet said it saw this one's clock (`seen`: the round trip is measured from it) the pace
/// does not hold, and nothing is asked: the frames after a late join are such.
fn kept_the_pace(who: &str, game: &mut Game, was: u64, other: usize, pace: u64) {
    if tick(game) <= was {
        return;
    }
    let state = net_state(game);
    let link = &state["links"][other];
    if !link["seen"].is_number() {
        return;
    }
    let Some(stood) = link["stood"].as_u64() else {
        return;
    };
    let lead = tick(game).saturating_sub(stood);
    assert!(
        lead <= pace,
        "{who} stepped to tick {} with the other taken {lead} ticks behind, at tick {stood}: more than the pace {pace}. {state}",
        tick(game)
    );
}

/// The window's `net.state`.
fn net_state(game: &mut Game) -> Value {
    let reply = game
        .control(
            &json!({"id": 1, "method": "engine.execute", "params": {"command": "net.state", "params": {}}})
                .to_string(),
        )
        .expect("net.state answers");
    let reply: Value = serde_json::from_str(&reply).expect("JSON");
    reply.get("result").cloned().unwrap_or(reply)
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

/// Presses the button `id` of the screen `screen` as the person at the window does.
fn press(game: &mut Game, screen: &str, id: &str) -> Value {
    let act = act(screen, id);
    let op = gamecraft_project::menu::MenuOp::from_params(
        act.as_object().expect("a button's act is an object"),
    )
    .expect("the act is an operation");
    game.menu_op(&op)
        .unwrap_or_else(|e| panic!("{id} on the {screen} screen: {e}"))
}

/// The text the field `id` of the open screen holds.
fn field(game: &Game, id: &str) -> String {
    game.session()
        .menu_field_value(id)
        .unwrap_or_else(|| panic!("no text field {id} on the open screen"))
}

/// A point of the laid-out menu, in the window's pixels.
fn at(p: [f32; 2]) -> [f64; 2] {
    [f64::from(p[0]), f64::from(p[1])]
}

/// Types `text` into the field `id` of the open screen as a person does: a click on its row
/// focuses it, Backspace erases what is there, and each character of `text` goes in.
fn type_into(game: &mut Game, id: &str, text: &str) {
    let _ = game.menu_frame(1280, 720);
    let placed = game.menu_placed().expect("the menu is open");
    let row = placed.row(id).unwrap_or_else(|| panic!("no row {id}")).area;
    let answer = game
        .menu_click(at(row.centre()))
        .expect("the menu took the click")
        .expect("the field is focused");
    assert_eq!(answer["focus"], json!(id), "{answer}");
    assert!(game.menu_typing(), "the keys go to the field");
    for _ in 0..field(game, id).chars().count() {
        game.input(gamecraft_engine::controls::Input::Backspace, true);
        game.input(gamecraft_engine::controls::Input::Backspace, false);
    }
    assert_eq!(field(game, id), "", "Backspace erased the field");
    for c in text.chars() {
        game.text(&c.to_string());
    }
    assert_eq!(field(game, id), text, "what was typed is the field's");
}

/// The window hosts the session the way a person makes it: *Host a game* on the start screen,
/// the relay's address typed on the host screen, *Host the game*. The button starts the world
/// at tick 0 and the window is seat 0.
fn host_through_menu(game: &mut Game, url: &str) {
    assert!(game.at_start_menu());
    press(game, "start", "host");
    assert_eq!(game.session().open_menu(), Some(("start", "host")));
    type_into(game, "address", url);
    let pressed = press(game, "host", "host");
    assert_eq!(pressed["refusal"], Value::Null, "{pressed}");
    assert_eq!(game.net_role(), Some("peer"));
}

/// The window joins the session the way a person makes it: *Join a game* on the start screen,
/// the relay's address typed on the join screen, *Join the game*: seat 1.
fn join_through_menu(game: &mut Game, url: &str) {
    assert!(game.at_start_menu());
    press(game, "start", "join");
    assert_eq!(game.session().open_menu(), Some(("start", "join")));
    type_into(game, "address", url);
    let pressed = press(game, "join", "join");
    assert_eq!(pressed["refusal"], Value::Null, "{pressed}");
    assert_eq!(game.net_role(), Some("peer"));
}

/// One frame of the two windows at the relay, the opener's hash of its tick kept: `hashes`
/// holds the opener's hash of every tick it stood on. What the pace promises is checked on
/// the way ([`kept_the_pace`]): the opener is seat 0 and the joiner seat 1.
fn frame_both(
    first: &mut Game,
    joiner: &mut Game,
    relay: &mut Relay,
    now: &mut u64,
    hashes: &mut Vec<String>,
    pace: u64,
) {
    let (first_was, joiner_was) = (tick(first), tick(joiner));
    *now += 1;
    relay.pump(*now);
    first.frame(DT);
    let _ = first.take_peer_lines();
    while hashes.len() as u64 <= tick(first) {
        hashes.push(hash(first));
    }
    joiner.frame(DT);
    kept_the_pace("the opener", first, first_was, 1, pace);
    kept_the_pace("the joiner", joiner, joiner_was, 0, pace);
}

/// A window that joins a Kindle Isle round late replays the confirmed ticks to the opener's
/// hash, and both go on together on one hash while the judge's scripts run: the round begins
/// by itself on both and the first lantern appears on both.
#[test]
fn a_window_that_joins_a_kindle_isle_round_late_reaches_the_opener_s_hash() {
    // The opener hosts: the session starts with its seat alone, and it plays five of the
    // judge's ticks (the clock counts 6, 12, ..., 30).
    let mut first = window();
    let mut joiner = window();
    let mut relay =
        Relay::bind("127.0.0.1:0", 2, first.session().document()).expect("the relay binds");
    relay.start_wait(2);
    let url = relay.url();
    host_through_menu(&mut first, &url);
    let pace = pace_of(&mut first);
    let mut now = 0u64;
    let mut hashes = vec![hash(&first)];
    while tick(&first) < ALONE_TO {
        now += 1;
        relay.pump(now);
        first.frame(DT);
        let _ = first.take_peer_lines();
        while hashes.len() as u64 <= tick(&first) {
            hashes.push(hash(&first));
        }
        assert!(now < 600, "the opener did not step to tick {ALONE_TO}");
    }
    assert_eq!(
        var(&first, "count"),
        30.0,
        "the judge's clock ran on the opener"
    );
    assert_eq!(hash(&first), hashes[ALONE_TO as usize]);

    // The second window joins the running round late: the records of the confirmed ticks are
    // replayed (the line says so), and it stands on the opener's hash of its tick.
    join_through_menu(&mut joiner, &url);
    let mut said = Vec::new();
    let mut replayed = false;
    for _ in 0..300 {
        frame_both(
            &mut first,
            &mut joiner,
            &mut relay,
            &mut now,
            &mut hashes,
            pace,
        );
        said.extend(joiner.take_peer_lines());
        let state = net_state(&mut joiner);
        let phase = state["phase"].as_str().unwrap_or("");
        assert!(
            !matches!(phase, "refused" | "failed" | "left"),
            "the joiner's session ended at phase {phase} ({}):\n  {}",
            state["reason"],
            said.join("\n  ")
        );
        if said
            .iter()
            .any(|line| line.contains("were replayed to tick"))
        {
            replayed = true;
            break;
        }
    }
    assert!(
        replayed,
        "the records of the session were not replayed to the joiner:\n  {}",
        said.join("\n  ")
    );
    // The relay says start at the tick the joiner stands on, and the session runs.
    let mut state = net_state(&mut joiner);
    for _ in 0..120 {
        if state["phase"] == "running" {
            break;
        }
        frame_both(
            &mut first,
            &mut joiner,
            &mut relay,
            &mut now,
            &mut hashes,
            pace,
        );
        let _ = joiner.take_peer_lines();
        state = net_state(&mut joiner);
        let phase = state["phase"].as_str().unwrap_or("");
        assert!(
            !matches!(phase, "refused" | "failed" | "left"),
            "the joiner's session ended at phase {phase} ({}):\n  {}",
            state["reason"],
            said.join("\n  ")
        );
    }
    assert_eq!(state["phase"], "running", "{state}");
    assert!(
        state["catch_up_ticks"]
            .as_u64()
            .is_some_and(|n| n >= ALONE_TO),
        "the joiner replayed the confirmed ticks: {state}"
    );
    assert_eq!(
        hash(&joiner),
        hashes
            .get(tick(&joiner) as usize)
            .expect("the opener stood on that tick")
            .as_str(),
        "the joiner stands on tick {} with another hash than the opener did",
        tick(&joiner)
    );
    assert!(
        var(&joiner, "count")
            .as_f64()
            .is_some_and(|n| n >= 30.0 && n.fract() == 0.0),
        "the judge's clock ran on the joiner too: {}",
        var(&joiner, "count")
    );

    // Both go on together: the round begins by the world's own rules (phase 1 at tick 120)
    // and the first lantern appears over the stone (tick 240), on the same hash all the way,
    // and each peer checks the other's hashes.
    // Both frame until each passed TOGETHER_TO. The opener's tick says nothing of the
    // joiner's at a frame: the pace lets either stand a tick or two ahead of the other (and a
    // packet the scheduler hands over late a tick more), so until 2026-12-22 this asked the
    // joiner to have kept up to the opener's tick exactly.
    for _ in 0..TOGETHER_TO + SETTLE_FRAMES {
        if tick(&first) >= TOGETHER_TO && tick(&joiner) >= TOGETHER_TO {
            break;
        }
        frame_both(
            &mut first,
            &mut joiner,
            &mut relay,
            &mut now,
            &mut hashes,
            pace,
        );
        let _ = joiner.take_peer_lines();
    }
    assert!(
        tick(&first) >= TOGETHER_TO && tick(&joiner) >= TOGETHER_TO,
        "both did not reach tick {TOGETHER_TO}: opener tick {}, joiner tick {}",
        tick(&first),
        tick(&joiner)
    );
    let mut together = false;
    for _ in 0..SETTLE_FRAMES {
        if tick(&first) == tick(&joiner) {
            together = true;
            break;
        }
        now += 1;
        relay.pump(now);
        if tick(&first) < tick(&joiner) {
            // The joiner a tick or two ahead of the opener (its catch-up): the opener goes on
            // to it.
            first.frame(DT);
            let _ = first.take_peer_lines();
            while hashes.len() as u64 <= tick(&first) {
                hashes.push(hash(&first));
            }
        } else {
            // The opener ahead by the pace: the joiner goes on to it.
            joiner.frame(DT);
            let _ = joiner.take_peer_lines();
        }
    }
    assert!(
        together,
        "both did not stand on one tick in {SETTLE_FRAMES} frames: opener tick {}, joiner tick {}",
        tick(&first),
        tick(&joiner)
    );
    for who in ["first", "joiner"] {
        let game = if who == "first" { &first } else { &joiner };
        assert_eq!(
            hash(game),
            hashes
                .get(tick(game) as usize)
                .expect("the opener stood on that tick")
                .as_str(),
            "{who} stands on another hash at tick {}",
            tick(game)
        );
        assert_eq!(var(game, "phase"), 1.0, "{who}: the round began");
        assert_eq!(
            var(game, "lantern"),
            1.0,
            "{who}: the first lantern is in play"
        );
        assert!(has(game, "Lantern 1"), "{who}: the lantern is in the world");
    }
    for game in [&mut first, &mut joiner] {
        let state = net_state(game);
        assert_eq!(state["phase"], "running", "{state}");
        assert_eq!(state["desync"], Value::Null, "{state}");
        assert!(
            state["hash_matched"].as_u64().is_some_and(|n| n > 0),
            "the peers checked each other's hashes: {state}"
        );
    }
}
