//! The window tells what is wrong with its session of peers, without a GPU (`src/game/net.rs`,
//! `Game::tell_peer_warning`): the engine's `warning` (`net.state`) is told once each time it
//! starts, as a notice, and the page shows it beside the canvas.
//!
//! The telling is the session's own: a window that leaves a session with its warning on tells
//! the first warning of its next session (2026-12-21, after batch24's observation). A warning
//! that is on from a session's first frame is a late joiner's: the first window opens the
//! session alone at a relay and goes on, the second joins late, the records of its confirmed
//! ticks are replayed, and while its frames are long the first goes eight ticks ahead, as far
//! as the rollback window lets it past what the joiner's inputs are known for. The joiner's
//! first frame of the running session finds it behind the present, it catches up without
//! input, and `net.state` says so from that frame on. Here the window's own code path stands
//! in for two native windows on one machine, over a relay bound in the test.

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

/// A frame as long as a page's is after it compiled its pipelines: a tenth of a second, four
/// ticks of the window's stepping.
const LONG_FRAME_S: f64 = 0.1;

/// Flat land and two players (`tests/relay_page.rs` plays the same): a late join on it
/// replays the opener's confirmed ticks to the opener's hash.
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

/// The window's `net.state`.
fn net_state(game: &mut Game) -> Value {
    let reply = game
        .control(
            &json!({"id": 1, "method": "engine.execute", "params": {"command": "net.state", "params": {}}})
                .to_string(),
        )
        .expect("net.state answers");
    let reply: Value = serde_json::from_str(&reply).expect("JSON");
    assert_eq!(reply["ok"], true, "{reply}");
    reply["result"].clone()
}

/// A window tells the first warning of each session of peers it is in, also when the last
/// session ended with its warning on (2026-12-21, after batch24's observation: the flag that
/// keeps a warning from being told twice stayed set over `net.leave`, so a session whose
/// warning was on from its first frame never told it; the counts in `net.state` were right).
/// The joiner tells its warning once, leaves with it on, and in its next session, begun the
/// same way at another relay (a relay whose session started seats no second session), tells
/// it again.
#[test]
fn a_window_tells_the_first_warning_of_a_new_session_after_leaving_with_one_on() {
    let mut first = Game::new(walkers_world());
    let mut joiner = Game::new(walkers_world());
    let mut now = 0u64;
    for session in 1..=2 {
        let mut relay =
            Relay::bind("127.0.0.1:0", 2, first.session().document()).expect("the relay binds");
        // The session starts two ticks after the first window's hello, with the seats that
        // are there: its own alone.
        relay.start_wait(2);
        let url = relay.url();
        first
            .join_peers(&url, 0, 2, "Early")
            .expect("the first window opens the session");
        let mut said = Vec::new();
        let mut stepped = false;
        for _ in 0..600 {
            now += 1;
            relay.pump(now);
            first.frame(DT);
            said.extend(first.take_peer_lines());
            if relay.started().is_some()
                && first.session().live().is_some_and(|sim| sim.tick() >= 30)
            {
                stepped = true;
                break;
            }
        }
        assert!(
            stepped,
            "session {session}: the relay did not start the first window's session, or it \
             stepped no 30 ticks:\n  {}",
            said.join("\n  ")
        );

        // The second window joins the running session late: the records of its confirmed
        // ticks are replayed (the line says so), and it waits for the relay's start.
        joiner
            .join_peers(&url, 1, 2, "Late")
            .expect("the second window joins late");
        let mut said = Vec::new();
        let mut replayed = false;
        for _ in 0..300 {
            now += 1;
            relay.pump(now);
            first.frame(DT);
            joiner.frame(DT);
            said.extend(joiner.take_peer_lines());
            let state = net_state(&mut joiner);
            let phase = state["phase"].as_str().unwrap_or("");
            assert!(
                !matches!(phase, "refused" | "failed" | "left"),
                "session {session}: the joiner's session ended at phase {phase} ({}):\n  {}",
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
            "session {session}: the records of the session were not replayed to the \
             joiner:\n  {}",
            said.join("\n  ")
        );

        // The first window's frames go on while the joiner's are long.
        for _ in 0..20 {
            now += 1;
            relay.pump(now);
            first.frame(DT);
        }
        // The joiner's first frame of the running session is a long one: it reads the relay's
        // start and the packets, and its ticks step behind the present, without input, so the
        // warning is on the first time the window asks, at this frame's end. (A frame of one
        // tick spends itself reading the inbox: the warning would come a frame later.)
        let mut said = Vec::new();
        joiner.frame(LONG_FRAME_S);
        said.extend(joiner.take_peer_lines());
        let state = net_state(&mut joiner);
        let warning = state["warning"].as_str().unwrap_or("").to_owned();
        assert_eq!(state["phase"], "running", "session {session}: {state}");
        assert!(
            state["ungiven_ticks"].as_u64().is_some_and(|n| n > 0),
            "session {session}: the joiner was not behind the present at its first frame of \
             the running session: {state}"
        );
        assert!(
            warning.contains("the empty record"),
            "session {session}: {warning}"
        );
        assert!(
            said.iter().any(|line| line.contains(&warning)),
            "session {session}: the window did not tell its session's first warning:\n  {}",
            said.join("\n  ")
        );
        // Told once: the warning goes on, and is not told again.
        for _ in 0..5 {
            now += 1;
            relay.pump(now);
            first.frame(DT);
            joiner.frame(DT);
            said.extend(joiner.take_peer_lines());
        }
        assert_eq!(
            said.iter().filter(|line| line.contains(&warning)).count(),
            1,
            "session {session}: the warning was told again:\n  {}",
            said.join("\n  ")
        );
        assert!(
            net_state(&mut joiner)["warning"]
                .as_str()
                .is_some_and(|w| !w.is_empty()),
            "session {session}: the warning went off before the joiner left"
        );
        // With the warning still on, the joiner leaves: its session ends here.
        joiner.leave().expect("the joiner leaves");
        assert_eq!(joiner.net_role(), None, "the joiner is no peer");
        first.leave().expect("the first window leaves");
        assert_eq!(first.net_role(), None, "the first window is no peer");
    }
}
