//! A window that dropped out of a session of peers comes back on the seat it left:
//! `net.join` with no `url` and no `seat` returns to the seat the window held last, with the
//! token of its welcome, which the relay acknowledges (docs/design/rollback.md, *a seat that
//! is given again*). A window that holds no seat is refused with a sentence that names both
//! parameters. The menu's button for it is kindle_isle_peers' *Join again*.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft::game::Game;
use gamecraft_net::Relay;
use gamecraft_sim::DT;
use gamecraft_world::{Character, Component, EntityDraft, Terrain, TerrainSource, World};
use serde_json::{Value, json};

/// The walkers of the net tests: two characters on a flat floor.
fn walkers_world() -> World {
    let mut world = World::new("two-walkers", 9);
    world.terrain = Some(Terrain {
        size_m: 128.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    for (name, x) in [("ana", 60.0), ("ben", 66.0)] {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: [x, 0.0, 60.0],
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .expect("an entity");
    }
    world
}

fn run(game: &mut Game, command: &str, params: Value) -> Result<Value, String> {
    let line = json!({"id": 1, "method": "engine.execute", "params": {"command": command, "params": params}})
        .to_string();
    let reply = game.control(&line).expect("the control answers");
    let reply: Value = serde_json::from_str(&reply).expect("JSON");
    if reply["ok"] == true {
        Ok(reply["result"].clone())
    } else {
        Err(reply["error"]["message"]
            .as_str()
            .unwrap_or(&reply.to_string())
            .to_string())
    }
}

#[test]
fn a_window_that_dropped_out_comes_back_on_its_seat_with_net_join_and_no_url_or_seat() {
    let mut first = Game::new(walkers_world());
    let mut joiner = Game::new(walkers_world());
    let mut relay =
        Relay::bind("127.0.0.1:0", 2, first.session().document()).expect("the relay binds");
    relay.start_wait(2);
    let url = relay.url();
    first
        .join_peers(&url, 0, 2, "Early")
        .expect("the first window opens the session");
    let mut now = 0u64;
    let mut started = false;
    for _ in 0..600 {
        now += 1;
        relay.pump(now);
        first.frame(DT);
        if relay.started().is_some() && first.session().live().is_some_and(|sim| sim.tick() >= 30) {
            started = true;
            break;
        }
    }
    assert!(
        started,
        "the relay did not start the first window's session"
    );
    joiner
        .join_peers(&url, 1, 2, "Late")
        .expect("the second window joins late");
    let mut seated = false;
    for _ in 0..600 {
        now += 1;
        relay.pump(now);
        first.frame(DT);
        joiner.frame(DT);
        let state = run(&mut joiner, "net.state", json!({})).expect("net.state answers");
        if state["phase"] == "running"
            && joiner.session().live().is_some_and(|sim| sim.tick() >= 40)
        {
            seated = true;
            break;
        }
    }
    assert!(seated, "the second window never played");
    // It drops out: net.leave ends its session, and the relay tells the other.
    run(&mut joiner, "net.leave", json!({})).expect("the window leaves");
    let mut left = false;
    for _ in 0..600 {
        now += 1;
        relay.pump(now);
        first.frame(DT);
        if relay.state_json()["peers"][1]["state"]
            .as_str()
            .is_some_and(|state| state == "absent")
        {
            left = true;
            break;
        }
    }
    assert!(
        left,
        "the relay did not see the second window leave: {}",
        relay.state_json()
    );
    // Back with neither `url` nor `seat`: the window knows both, and the token. An agent
    // starts the world over itself first, as for any session of peers after a game (the
    // menu's button does it for a person: kindle_isle_peers' *Join again*).
    run(&mut joiner, "sim.stop", json!({})).expect("the world stops");
    run(&mut joiner, "sim.start", json!({})).expect("the world starts over");
    let answer = run(&mut joiner, "net.join", json!({"peers": 2, "name": "Late"}))
        .expect("the window comes back on the seat it held");
    assert_eq!(answer["seat"], json!(1), "{answer}");
    let mut back = false;
    for _ in 0..600 {
        now += 1;
        relay.pump(now);
        first.frame(DT);
        joiner.frame(DT);
        let state = run(&mut joiner, "net.state", json!({})).expect("net.state answers");
        let phase = state["phase"].as_str().unwrap_or("");
        assert!(
            !matches!(phase, "refused" | "failed"),
            "the returning window was refused: {state}"
        );
        if phase == "running" && joiner.session().live().is_some_and(|sim| sim.tick() >= 50) {
            back = true;
            break;
        }
    }
    assert!(back, "the returning window never played again");
    let held = relay.state_json()["peers"][1]["held"]["takings"]
        .as_u64()
        .expect("the relay says how many times the seat was taken");
    assert_eq!(
        held,
        2,
        "the seat was taken again by its holder: {}",
        relay.state_json()
    );
}

#[test]
fn a_window_that_holds_no_seat_is_refused_by_net_join_without_url_or_seat_naming_both() {
    let mut alone = Game::new(walkers_world());
    let why = run(&mut alone, "net.join", json!({"peers": 2}))
        .expect_err("a window that holds no seat cannot come back on one");
    assert!(
        why.contains("`url`") && why.contains("`seat`"),
        "the sentence names both parameters: {why}"
    );
}
