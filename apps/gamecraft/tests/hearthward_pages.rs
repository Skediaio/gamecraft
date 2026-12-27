//! Hearthward in two pages and a window, without a GPU (`src/game/net.rs`,
//! `src/game/plan.rs`): the window's own code path stands in for a native window and for two
//! pages (`net_pictures` draws the same stand-ins). The window serves the example's project
//! (`net.host {play: false}`: it hosts and watches, and every character is the seats'), an
//! agent at its control channel is the warden (Play, then the commands of the warden's plan),
//! and two windows that joined it play the two keepers, each following its plan of
//! `examples/hearthward/plans/` against what its client shows. The first takes the ember,
//! carries it to the handing stone and puts it down; the second takes it on and carries it
//! into the hearth.
//!
//! The oracles: both plans are done and neither failed; the round is won on the server (the
//! objective, `phase` 3, one hand-off) and every client's document says so; every replica a
//! client holds is the server's of the tick it is labelled with; each keeper's prediction
//! matched the server's exact state of its character for most ticks and was corrected for
//! the rest (the pick-up and the putting down are the client's own command's result); the
//! interest checks of each seat all agreed, so nothing was repaired; and the server's journal
//! replays to its hash.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use gamecraft::game::{Game, Start};
use gamecraft_net::{Replica, capture};
use gamecraft_sim::DT;
use gamecraft_world::{EntityId, VarValue};
use serde_json::{Value, json};

fn example() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest.join("../../examples/hearthward")
}

fn plan(name: &str) -> Value {
    let text = std::fs::read_to_string(example().join("plans").join(format!("{name}.json")))
        .expect("the plan's file");
    serde_json::from_str(&text).expect("the plan is JSON")
}

/// A window of Hearthward's project, playing at once (no start menu).
fn window(menu: bool) -> Game {
    let project = example().join("project");
    let project = std::fs::canonicalize(&project).expect("the project");
    Game::from_project(
        &project,
        &Start {
            menu,
            ..Start::default()
        },
    )
    .expect("the window opens Hearthward")
}

/// Lets the reader threads hand over what was written.
fn settle() {
    std::thread::yield_now();
    std::thread::sleep(std::time::Duration::from_millis(1));
}

/// The command `command` with `params` on the host's own session, as a line of its control
/// channel; must succeed.
fn run(host: &mut Game, command: &str, params: Value) -> Value {
    let line = json!({"id": 0, "method": "engine.execute", "params": {"command": command, "params": params}});
    let reply: Value = serde_json::from_str(&host.control(&line.to_string()).expect("a reply"))
        .expect("the reply is JSON");
    assert_eq!(reply["ok"], true, "{command}: {reply}");
    reply["result"].clone()
}

/// The server's `sim.state` without its hash (the hash would walk every entity).
fn state_of(host: &mut Game) -> Value {
    run(host, "sim.state", json!({"hash": false}))
}

/// The values of the `phase` and `passes` variables of the world `game` shows.
fn vars_of(game: &Game) -> (Option<Value>, Option<Value>) {
    let world = game.session().current_world();
    (
        world.vars.get("phase").map(VarValue::to_json),
        world.vars.get("passes").map(VarValue::to_json),
    )
}

/// The objective `hearth`'s status in `state` (`sim.state`'s answer).
fn objective(state: &Value) -> &str {
    state["objectives"]
        .as_array()
        .expect("objectives")
        .iter()
        .find(|o| o["id"] == "hearth")
        .expect("the objective")["status"]
        .as_str()
        .expect("a status")
}

/// The server's replicas of each tick it stepped.
struct ServerReplicas(BTreeMap<u64, BTreeMap<EntityId, Replica>>);

impl ServerReplicas {
    fn note(&mut self, host: &Game) {
        if let Some(sim) = host.session().live() {
            self.0.insert(sim.tick(), capture(sim));
        }
    }
}

/// Plays the round: the hosting window frames at sixty a second; the two joined ones, the
/// pages' stand-ins, take `guest_frame_s` each (a software renderer's). Returns the windows
/// (host first), the server's replicas by tick and the server's state at the end.
fn play_round(guest_frame_s: f64) -> (Vec<Game>, ServerReplicas, Value) {
    let guest_every = (guest_frame_s / DT).round() as u32;
    // The warden's commands, as its plan gives them: each after a wait of so many of the
    // host's ticks. Play first: the game begins (the start menu's own command).
    let mut warden: Vec<(u64, &str, Value)> =
        vec![(0, "var.set", json!({"name": "phase", "value": 1}))];
    let warden_plan = plan("warden");
    for step in warden_plan.as_array().expect("the warden's plan") {
        let wait = step["wait"].as_u64().unwrap_or(0);
        if let Some(command) = step["request"].as_str() {
            warden.push((wait.max(1), command, step["params"].clone()));
        }
    }

    let mut host = window(false);
    let url = host
        .control(
            &json!({"id": 0, "method": "engine.execute", "params": {"command": "net.host",
                "params": {"port": 0, "play": false}}})
            .to_string(),
        )
        .expect("a reply");
    let url: Value = serde_json::from_str(&url).expect("JSON");
    assert_eq!(url["ok"], true, "{url}");
    assert_eq!(url["result"]["play"], false, "{url}");
    let url = url["result"]["url"]
        .as_str()
        .expect("the address")
        .to_string();
    assert!(url.starts_with("ws://127.0.0.1:"), "{url}");
    assert_eq!(host.net_role(), Some("server"));

    let mut first = window(false);
    let mut second = window(false);
    first.join(&url).expect("the first keeper joins");
    second.join(&url).expect("the second keeper joins");
    assert!(
        first.follow_plan(&plan("first-keeper")).is_ok(),
        "the first keeper follows its plan"
    );
    second
        .follow_plan(&plan("second-keeper"))
        .expect("the second keeper's plan");
    assert_eq!(first.plan_state()["done"], false);

    let mut windows = vec![host, first, second];
    let mut seated = [false; 2];
    let mut server = ServerReplicas(BTreeMap::new());
    let mut next = 0;
    let tick_offset = windows[0].session().live().map_or(0, |sim| sim.tick());
    let mut end = None;
    // The host frames sixty times a second; the guests once every `guest_every` of its ticks.
    // The round lasts two minutes at most: the host's tick bounds the loop.
    while windows[0]
        .session()
        .live()
        .is_none_or(|sim| sim.tick() < tick_offset + 9000)
    {
        windows[0].frame(DT);
        let frame = windows[0].session().live().map_or(0, |sim| sim.tick());
        if frame % u64::from(guest_every) == u64::from(guest_every) - 1 {
            for game in &mut windows[1..] {
                game.frame(guest_frame_s);
            }
            settle();
        }
        let tick = frame.saturating_sub(tick_offset);
        // The warden's commands on the host's control channel, at their ticks.
        while next < warden.len() && tick >= warden[next].0 {
            let (_, command, params) = &warden[next];
            run(&mut windows[0], command, params.clone());
            next += 1;
        }
        for (index, game) in windows[1..].iter().enumerate() {
            if game.joined_character().is_some() && !seated[index] {
                seated[index] = true;
            }
        }
        server.note(&windows[0]);
        let won = windows[1..]
            .iter()
            .all(|game| game.plan_state()["done"] == true)
            && objective(&state_of(&mut windows[0])) == "done";
        if won {
            end = Some(frame);
            break;
        }
    }
    let end = end.unwrap_or_else(|| {
        panic!(
            "the round did not end: first {}, second {}",
            windows[1].plan_state(),
            windows[2].plan_state()
        )
    });
    // Half a second more, so that what the last steps sent arrives: the host every tick,
    // the guests at their own pace.
    for i in 0..(30 * guest_every.max(1)) {
        windows[0].frame(DT);
        if i % guest_every == guest_every - 1 {
            for game in &mut windows[1..] {
                game.frame(guest_frame_s);
            }
            settle();
        }
        server.note(&windows[0]);
    }
    let state = run(&mut windows[0], "sim.state", json!({}));
    println!(
        "hearthward pages: the round was won at frame {end}, tick {}; state {}",
        state["tick"],
        state.pointer("/hash").unwrap_or(&Value::Null)
    );

    // Both plans are done, and neither failed.
    for (name, game) in [("first", &windows[1]), ("second", &windows[2])] {
        let plan = game.plan_state();
        assert_eq!(plan["done"], true, "{name}: {plan}");
        assert_eq!(plan["failed"], Value::Null, "{name}: {plan}");
    }
    // The first keeper took the ember and put it down once; the second took it once.
    let did = |game: &Game, what: &str| {
        game.plan_state()["log"]
            .as_array()
            .expect("the log")
            .iter()
            .filter(|entry| entry["did"] == what)
            .count()
    };
    assert_eq!(did(&windows[1], "take"), 1);
    assert_eq!(did(&windows[1], "put_down"), 1);
    assert_eq!(did(&windows[2], "take"), 1);

    // Won on the server: the objective is done, phase 3, one hand-off, the second keeper
    // holds the ember in the hearth.
    assert_eq!(objective(&state), "done", "{state}");
    assert_eq!(state["trigger_errors"], json!([]), "{state}");
    assert_eq!(state["problems"], json!([]), "{state}");
    assert_eq!(
        vars_of(&windows[0]),
        (Some(json!(3.0)), Some(json!(1.0))),
        "phase 3 and one pass on the server"
    );
    let second_keeper = windows[2]
        .joined_character()
        .expect("the second keeper's character");
    let ember = windows[0]
        .session()
        .current_world()
        .find("Ember")
        .expect("the ember");
    assert_eq!(
        windows[0]
            .session()
            .live()
            .expect("the server's simulation")
            .holder_of(ember),
        Some(second_keeper),
        "the second keeper holds the ember"
    );

    // Every client's document says the round is over.
    for (name, game) in [("first", &windows[1]), ("second", &windows[2])] {
        let shown = game.session().current_world();
        assert!(
            shown
                .objectives
                .iter()
                .any(|o| o.id == "hearth" && o.status == gamecraft_world::ObjectiveStatus::Done),
            "{name}: {:?}",
            shown.objectives
        );
        assert_eq!(
            vars_of(game),
            (Some(json!(3.0)), Some(json!(1.0))),
            "{name}"
        );
    }

    // Every replica a client holds is the server's of the tick it is labelled with; a client
    // that was never within reach of an entity was never sent it (there is none far here).
    let mut checked = 0;
    for (name, game) in [("first", 1_usize), ("second", 2)] {
        let game = &mut windows[game];
        let state = game
            .host_mut()
            .execute("net.state", &json!({}))
            .expect("net.state");
        assert_eq!(state["state"], "seated", "{name}: {state}");
        let held = game.net_held().expect("a joined client");
        for (id, tick, replica) in &held {
            let server = server.0.get(tick).and_then(|tick| tick.get(id));
            assert_eq!(server, Some(replica), "{name}, entity {id:?}, tick {tick}");
            checked += 1;
        }
        assert!(
            held.len() >= 3,
            "{name}: the keepers and the ember: {held:?}"
        );
    }
    println!("hearthward pages: {checked} held replicas checked, each the server's of its tick");

    // The prediction of each keeper: most of the server's exact states matched bit for bit;
    // the pick-up and the putting down are the character's own command's result, which the
    // client cannot foresee, and were corrected; nothing was dropped.
    for (name, index) in [("first", 1_usize), ("second", 2)] {
        let profile = windows[index]
            .host_mut()
            .execute("net.profile", &json!({}))
            .expect("net.profile");
        let prediction = &profile["prediction"];
        println!("hearthward pages: {name} keeper's prediction: {prediction}");
        assert!(
            prediction["predicted"].as_u64().unwrap_or(0) > 600,
            "{name}: {profile}"
        );
        let matched = prediction["matched"].as_u64().unwrap_or(0);
        let corrected = prediction["corrected"].as_u64().unwrap_or(0);
        assert!(matched > 100, "{name}: {profile}");
        assert!(matched > corrected, "{name}: {profile}");
        if guest_every == 1 {
            assert_eq!(prediction["dropped"], json!(0), "{name}: {profile}");
        } else {
            // A page of a second reads a second of the server's states between two frames;
            // those of ticks its restarted prediction passed are dropped, each under a newer
            // one: fewer than one in ten.
            let dropped = prediction["dropped"].as_u64().unwrap_or(0);
            let predicted = prediction["predicted"].as_u64().unwrap_or(1);
            assert!(dropped * 10 < predicted, "{name}: {profile}");
        }
        assert_eq!(
            profile["seat"],
            if name == "first" { json!(1) } else { json!(2) },
            "{name}: {profile}"
        );
    }

    // The interest checks of each seat agreed: nothing differed and nothing was repaired.
    let net = run(&mut windows[0], "net.state", json!({}));
    let seats = net["seats"].as_array().expect("the seats");
    assert_eq!(seats.len(), 2, "{net}");
    for seat in seats {
        assert_eq!(seat["state"], "connected", "{seat}");
        let interest = &seat["interest"];
        let sent = interest["checks_sent"].as_u64().expect("checks sent");
        assert!(
            sent >= 5,
            "{seat}: a round of half a minute checks its interest often"
        );
        if guest_every == 1 {
            // Every check was answered with the server's hash, or its answer is on its way:
            // the last check may have gone out ticks before the state was read, and the answer
            // needs the link there and back. At most one waits (a check every `check_ticks`),
            // and none was lost (2026-12-27: on a full machine `matched` was 8 of 9 `sent`,
            // the ninth on its way; the state did not say so, and the test asked too much).
            let matched = interest["matched"].as_u64().expect("matched");
            let waiting = interest["waiting"].as_u64().expect("waiting");
            assert!(waiting <= 1, "{seat}: at most one check on its way");
            assert_eq!(
                sent,
                matched + waiting,
                "{seat}: every check answered or waiting"
            );
            assert_eq!(interest["unanswered"], json!(0), "{seat}");
            assert_eq!(interest["differed"], json!(0), "{seat}");
            assert_eq!(interest["repairs"], json!(0), "{seat}");
        } else {
            // A page of a second a frame answers a check a second late, after more of the
            // server's records came than the check's tick knew: some checks differ, each
            // repaired, and what it holds at the end is the server's (below). Measured:
            // 5 of 29 differed, 2 repairs; the lead covering the frame (2026-12-11) changed
            // the inputs, not this.
            let differed = interest["differed"].as_u64().unwrap_or(0);
            let repairs = interest["repairs"].as_u64().unwrap_or(0);
            let matched = interest["matched"].as_u64().unwrap_or(0);
            // (the last check may still be on its way back).
            assert!(sent - matched - differed <= 1, "{seat}");
            assert!(
                differed * 4 <= sent,
                "{seat}: at most a quarter of the checks differ"
            );
            assert!(repairs <= differed, "{seat}");
        }
        assert_eq!(interest["misses_in_a_row"], json!(0), "{seat}");
        assert_eq!(seat["bad_packets"], json!(0), "{seat}");
        assert_eq!(seat["bad_messages"], json!(0), "{seat}");
        // At sixty frames a second a keeper asks for the ember from where its prediction
        // stands, a round trip ahead of the server: within reach. A page of a second is its
        // lead ahead (a hundred ticks at most), out of reach for its first asks: refused a
        // few times, then taken.
        let refused = seat["refused_requests"].as_u64().expect("refused requests");
        let missing = seat["inputs"]["missing"].as_u64().unwrap_or(1);
        let applied = seat["inputs"]["applied"].as_u64().expect("applied");
        if guest_every == 1 {
            assert_eq!(refused, 0, "{seat}");
            assert!(missing <= 12, "{seat}");
        } else {
            assert!(refused <= 40, "{seat}: a few refusals at most, not a storm");
            // A page that shows a frame a second sends, each frame, the inputs of the ticks
            // its prediction caught up. With a lead of the round trip and two ticks the older
            // part of each burst came after its tick (measured: 57 of 3422); the lead covers
            // the frame too, and every tick has its own input.
            assert_eq!(missing, 0, "{seat}: every tick has its input");
        }
        println!(
            "hearthward pages: seat {} ({}) checks {}, matched, inputs applied {}, missing {}",
            seat["seat"], seat["name"], sent, applied, seat["inputs"]["missing"]
        );
    }
    // The server kept no character for itself: the seats play both keepers.
    let mut played: Vec<u64> = seats
        .iter()
        .flat_map(|seat| seat["entities"].as_array().expect("entities").iter())
        .filter_map(Value::as_u64)
        .collect();
    played.sort();
    let keepers: Vec<u64> = windows[0]
        .session()
        .current_world()
        .entities()
        .filter(|e| e.character().is_some())
        .map(|e| e.id.0)
        .collect();
    assert_eq!(played, keepers, "both keepers are the seats'");
    assert_ne!(windows[1].joined_character(), windows[2].joined_character());

    // The server's journal replays to its hash.
    let journal = windows[0].session().journal().expect("a journal");
    let ran: Vec<&str> = journal
        .entries
        .iter()
        .map(|e| e.command.as_str())
        .filter(|c| c.starts_with("body.") || *c == "entity.add")
        .collect();
    assert_eq!(
        ran,
        [
            "entity.add",
            "body.pick_up",
            "body.put_down",
            "body.pick_up"
        ],
        "{ran:?}"
    );
    let replay = journal.replay(None).expect("the replay");
    assert!(
        replay.divergence.is_none(),
        "the journal does not replay to its hash: {:?}",
        replay.divergence
    );

    // What each window was told: the seats joined, the messages of the round.
    for game in &mut windows {
        let told = game.take_notices().join("\n");
        assert!(!told.contains("Error"), "{told}");
    }
    windows[1].leave().expect("net.leave");
    windows[2].leave().expect("net.leave");
    windows[0].leave().expect("net.leave");
    (windows, server, state)
}

#[test]
fn hearthward_is_won_by_two_keepers_in_joined_windows_and_a_warden_at_the_serving_window() {
    play_round(DT);
}

#[test]
fn the_round_is_still_won_by_pages_whose_frames_take_a_second() {
    // A page on a software renderer shows a frame a second or slower: its prediction catches
    // up in one burst a frame, and the keeper's plan decides each of those ticks from where
    // the prediction has its character, not once a frame from an old state (with a decision
    // a frame the keepers never reach). A frame longer than the lead (a hundred ticks at
    // most) leaves the ticks beyond it unsteered, as no input reaches the server for them in
    // time: a page of three seconds a frame does not win the round (measured, 2026-12-11).
    let (_, _, state) = play_round(60.0 * DT);
    println!(
        "hearthward pages of a second: the round was won at tick {}",
        state["tick"]
    );
}

#[test]
fn a_window_that_hosts_playing_keeps_its_character_and_one_that_watches_keeps_none() {
    let mut playing = window(false);
    let answer = playing
        .control(
            &json!({"id": 0, "method": "engine.execute", "params": {"command": "net.host",
                "params": {"port": 0}}})
            .to_string(),
        )
        .expect("a reply");
    let answer: Value = serde_json::from_str(&answer).expect("JSON");
    assert_eq!(answer["result"]["play"], true, "{answer}");
    playing.frame(DT);
    let own = playing.player().expect("the window's own character");
    let mut guest = window(false);
    guest
        .join(answer["result"]["url"].as_str().expect("the address"))
        .expect("joins");
    for _ in 0..400 {
        playing.frame(DT);
        guest.frame(DT);
        settle();
        if guest.joined_character().is_some() {
            break;
        }
    }
    let given = guest.joined_character().expect("a seat within 400 frames");
    assert_ne!(given, own, "the host keeps its own character");
    let profile = playing
        .host_mut()
        .execute("net.profile", &json!({}))
        .expect("net.profile");
    assert_eq!(profile["play"], true, "{profile}");
    // A window that watches hosts and sends no input of its own: the profile says so.
    let mut watching = window(false);
    let answer = watching
        .control(
            &json!({"id": 0, "method": "engine.execute", "params": {"command": "net.host",
                "params": {"port": 0, "play": false}}})
            .to_string(),
        )
        .expect("a reply");
    let answer: Value = serde_json::from_str(&answer).expect("JSON");
    let url = answer["result"]["url"]
        .as_str()
        .expect("the address")
        .to_string();
    let first = watching.player();
    for _ in 0..30 {
        watching.frame(DT);
    }
    assert_eq!(
        watching.player(),
        first,
        "the camera still follows a character"
    );
    let profile = watching
        .host_mut()
        .execute("net.profile", &json!({}))
        .expect("net.profile");
    assert_eq!(profile["play"], false, "{profile}");
    let mut guest = window(false);
    guest.join(&url).expect("joins");
    for _ in 0..400 {
        watching.frame(DT);
        guest.frame(DT);
        settle();
        if guest.joined_character().is_some() {
            break;
        }
    }
    let given = guest.joined_character().expect("a seat within 400 frames");
    let characters: Vec<EntityId> = watching
        .session()
        .current_world()
        .entities()
        .filter(|e| e.character().is_some())
        .map(|e| e.id)
        .collect();
    assert_eq!(
        characters.first(),
        Some(&given),
        "the first character is the seat's"
    );
    // The seat's own input reached the server (the character is driven from the seat): the
    // window stored none for it. A watching window sends no input: what the simulation has
    // of the seat's character came over the network, as `net.state` counts.
    let state = watching
        .host_mut()
        .execute("net.state", &json!({}))
        .expect("net.state");
    let seat = &state["seats"][0];
    assert_eq!(seat["entities"][0], given.0, "{seat}");
    assert!(!watching.net_plays(), "the window plays nobody");
}

/// A page the server let go mid-round returns to its seat from the document it opened with.
/// Found in the browser smoke (2026-12-11): the returning page was refused, `the server's
/// project has the fingerprint 17b2a25fc11c5331 and this client's 40e41ce228cd87ae`: the
/// document it was left with, with the round's edits and its view of the server's world in
/// it, is not the project's, which the hello promises. So the opening document is kept for
/// the return, and the server sends its document afresh, the edits with it.
#[test]
fn a_page_let_go_mid_round_returns_to_its_seat_from_the_document_it_opened() {
    let mut host = window(false);
    let url = run(&mut host, "net.host", json!({"port": 0, "play": false}))["url"]
        .as_str()
        .expect("the address")
        .to_string();
    let opening = window(false);
    let opened_with = gamecraft_net::identity::fingerprint(opening.session().document());
    let mut guest = window(false);
    guest
        .join_returning(&url)
        .expect("the window joins, to return");
    let mut own = None;
    for _ in 0..400 {
        host.frame(DT);
        guest.frame(DT);
        settle();
        if let Some(id) = guest.joined_character() {
            own = Some(id);
            break;
        }
    }
    let own = own.expect("the server gives the window a seat within 400 frames");

    // The warden plays: the document changes, and the change travels into the guest's.
    run(&mut host, "var.set", json!({"name": "phase", "value": 1}));
    run(
        &mut host,
        "entity.add",
        json!({"name": "Ember", "position": [-8.5, 0.0, 1.0]}),
    );
    for _ in 0..30 {
        host.frame(DT);
        guest.frame(DT);
        settle();
    }
    assert!(
        guest
            .session()
            .current_world()
            .entities()
            .any(|e| e.name == "Ember"),
        "the edit travelled"
    );
    assert_ne!(
        gamecraft_net::identity::fingerprint(guest.session().current_world()),
        opened_with,
        "the document the guest is left with is not the one it opened"
    );

    // The guest's frames stop for longer than the timeout: the server lets its seat go and
    // closes its socket; the guest's next frames return to the seat.
    for _ in 0..700 {
        host.frame(DT);
    }
    settle();
    let mut told = Vec::new();
    for _ in 0..400 {
        host.frame(DT);
        guest.frame(DT);
        settle();
        told.extend(guest.take_notices());
        if guest.joined_character() == Some(own) && told.iter().any(|l| l.contains("returns")) {
            break;
        }
    }
    let said = told
        .iter()
        .find(|line| line.contains("returns to seat"))
        .unwrap_or_else(|| panic!("not told of a return: {told:?}"));
    assert!(said.contains("returns to seat 1 (1 of 3)"), "{said}");
    assert!(
        !told.iter().any(|line| line.contains("the server refused")),
        "{told:?}"
    );
    assert_eq!(
        guest.joined_character(),
        Some(own),
        "seated again with the same character: {:?}",
        guest.net_brief()
    );
    assert_eq!(guest.link_brief()["returns"], 1);
    for _ in 0..10 {
        host.frame(DT);
        guest.frame(DT);
        settle();
    }
    assert_eq!(
        vars_of(&guest).0.and_then(|phase| phase.as_f64()),
        Some(1.0),
        "the server's document, afresh, with the round's edits"
    );
}

#[test]
fn a_plan_is_refused_where_it_cannot_run_and_a_bad_one_names_the_step() {
    // A window in no session keeps the plan until it joins one (a page reads its `?plan=`
    // before it joins), and a wrong one is refused there too, naming its step.
    let mut game = window(false);
    let error = game
        .follow_plan(&json!([{"sprint": [0, 0]}]))
        .expect_err("a bad plan");
    assert!(
        error.contains("plan step 0: give exactly one of"),
        "{error}"
    );
    assert_eq!(game.plan_state(), Value::Null, "a refused plan is kept");
    game.follow_plan(&plan("second-keeper"))
        .expect("a good plan is kept");
    assert_eq!(game.plan_state()["steps"], json!(5));
    assert_eq!(game.plan_state()["step"], json!(0));
    let mut host = window(false);
    let answer = host
        .control(
            &json!({"id": 0, "method": "engine.execute", "params": {"command": "net.host",
                "params": {"port": 0, "play": false}}})
            .to_string(),
        )
        .expect("a reply");
    let answer: Value = serde_json::from_str(&answer).expect("JSON");
    let url = answer["result"]["url"]
        .as_str()
        .expect("the address")
        .to_string();
    assert!(
        host.follow_plan(&json!([{"walk_to": [0, 0]}])).is_err(),
        "a window that serves follows no plan"
    );
    game.join(&url).expect("joins");
    assert_eq!(
        game.plan_state()["steps"],
        json!(5),
        "the plan it kept is the one it follows once joined"
    );
    let error = game
        .follow_plan(&json!([{"walk_to": [0, "north"]}]))
        .expect_err("a bad point");
    assert!(error.contains("plan step 0: `walk_to` is"), "no: {error}");
    game.follow_plan(&plan("second-keeper"))
        .expect("a good plan");
    assert_eq!(game.plan_state()["steps"], json!(5));
    // Following another plan takes its place; an empty plan is done at once.
    game.follow_plan(&json!([])).expect("an empty plan");
    for _ in 0..10 {
        game.frame(DT);
    }
    assert!(game.plan_state()["done"] == true);
}
