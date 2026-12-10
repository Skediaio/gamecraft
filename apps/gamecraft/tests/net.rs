//! The window in a network session, without a GPU (`src/game/net.rs`): a window hosts its
//! world and another joins it over a socket, on this machine's loopback interface.
//!
//! - The host serves with `net.host` and plays on for its seats; the guest joins with
//!   `net.join`, gets a seat and a character, and its keys walk that character in the host's
//!   world while the guest shows it where the host has it.
//! - A joined window runs no world command of its own: what it asks goes to the server, and
//!   the server's answer comes back on its control channel; what is the player's own stays
//!   here. Its F6, F5, F9 and P are refused with a sentence.
//! - `net.leave` gives each window its own world again; a seat the host sends away sees its
//!   connection end and leaves by itself.
//! - Over a link that takes its time, the inputs of a joined window reach the server before
//!   the tick they are stamped for, and a window whose frames are slow still drives its
//!   character: an input for every tick it catches up.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    // The distance between two shown positions is the test's, not the simulation's.
    clippy::disallowed_methods
)]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use gamecraft::game::Game;
use gamecraft::input::Key;
use gamecraft_sim::DT;
use gamecraft_world::{Character, Component, EntityDraft, EntityId, Terrain, TerrainSource, World};
use serde_json::{Value, json};

/// Flat land and two players six metres apart: what `gamecraft-cli`'s `net_play` plays.
fn world() -> World {
    let mut world = World::new("net", 9);
    world.terrain = Some(Terrain {
        size_m: 128.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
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

/// Lets the reader threads hand over what was written: a millisecond is many ticks of
/// scheduling, and the protocol takes any latency.
fn settle() {
    std::thread::yield_now();
    std::thread::sleep(Duration::from_millis(1));
}

/// Runs a frame of each window.
fn both(host: &mut Game, guest: &mut Game) {
    host.frame(DT);
    guest.frame(DT);
    settle();
}

/// Where the simulation `game` shows has the character `id`.
fn shown(game: &Game, id: EntityId) -> [f64; 3] {
    game.session()
        .live()
        .and_then(|sim| sim.character_state(id))
        .expect("the character is simulated")
        .position
}

fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// A host serving its world and a guest seated in it.
fn host_and_guest() -> (Game, Game, EntityId) {
    let mut host = Game::new(world());
    let mut guest = Game::new(world());
    let url = host.serve(0).expect("the window serves its world");
    assert!(url.starts_with("ws://127.0.0.1:"), "{url}");
    assert_eq!(host.served_url().as_deref(), Some(url.as_str()));
    assert_eq!(host.net_role(), Some("server"));
    host.frame(DT);
    assert!(
        host.session().is_playing(),
        "a server plays for its seats from the moment it serves"
    );
    guest.join(&url).expect("the window joins the server");
    assert_eq!(guest.net_role(), Some("client"));
    assert_eq!(guest.joined_character(), None, "no seat yet");
    let mut own = None;
    for _ in 0..400 {
        both(&mut host, &mut guest);
        if let Some(id) = guest.joined_character() {
            own = Some(id);
            break;
        }
    }
    let own = own.expect("the server gives the window a seat within 400 frames");
    (host, guest, own)
}

#[test]
fn a_window_serves_its_world_and_a_joined_window_walks_its_seats_character() {
    let (mut host, mut guest, own) = host_and_guest();
    assert_eq!(
        guest.player(),
        Some(own),
        "the window plays its seat's character"
    );
    let start = shown(&host, own);
    let seen = shown(&guest, own);
    assert!(apart(start, seen) < 0.6, "host {start:?}, guest {seen:?}");

    // W held: the guest's character walks in the host's world, and the guest shows it where
    // the host has it.
    guest.key(Key::Forward, true);
    for _ in 0..90 {
        both(&mut host, &mut guest);
    }
    let walked = shown(&host, own);
    assert!(
        apart(start, walked) > 1.0,
        "the character did not walk: {start:?} to {walked:?}"
    );
    let seen = shown(&guest, own);
    assert!(
        apart(walked, seen) < 1.0,
        "the guest shows {seen:?}, the host has {walked:?}"
    );
    guest.key(Key::Forward, false);
    for _ in 0..60 {
        both(&mut host, &mut guest);
    }
    let stopped = shown(&host, own);
    assert!(
        apart(walked, stopped) < 1.5,
        "it went on after W: {stopped:?}"
    );

    // What the link and the prediction counted.
    let profile = guest
        .host_mut()
        .execute("net.profile", &json!({}))
        .expect("net.profile");
    assert_eq!(profile["role"], "client");
    assert_eq!(profile["seat"], 1);
    assert!(
        profile
            .pointer("/counted/packets/sent")
            .and_then(Value::as_u64)
            > Some(0),
        "{profile}"
    );
    assert!(
        profile
            .pointer("/counted/packets/received")
            .and_then(Value::as_u64)
            > Some(0),
        "{profile}"
    );
    assert!(
        profile
            .pointer("/counted/bytes/received")
            .and_then(Value::as_u64)
            > Some(0),
        "{profile}"
    );
    assert!(
        profile
            .pointer("/prediction/predicted")
            .and_then(Value::as_u64)
            > Some(0),
        "{profile}"
    );
    // The server's states were compared with the prediction, none skipped: as the prediction
    // applies each input at the tick the server does, they matched.
    assert!(
        profile
            .pointer("/prediction/matched")
            .and_then(Value::as_u64)
            > Some(0),
        "the server's states were compared with the prediction: {profile}"
    );
    assert_eq!(
        profile
            .pointer("/prediction/dropped")
            .and_then(Value::as_u64),
        Some(0),
        "no state of a tick the prediction did not reach: {profile}"
    );
    assert_eq!(
        profile
            .pointer("/prediction/corrected")
            .and_then(Value::as_u64),
        Some(0),
        "the prediction applied each input at the tick the server did: {profile}"
    );
    let state = guest
        .host_mut()
        .execute("net.state", &json!({}))
        .expect("net.state");
    assert_eq!(state["state"], "seated");
    assert_eq!(state["entities"][0], own.0);
    let served = host
        .host_mut()
        .execute("net.profile", &json!({}))
        .expect("net.profile on the server");
    assert_eq!(served["role"], "server");
    assert_eq!(served["seats"][0]["seat"], 1);
    assert!(
        served
            .pointer("/counted/packets/received")
            .and_then(Value::as_u64)
            > Some(0),
        "{served}"
    );
    let served = host
        .host_mut()
        .execute("net.state", &json!({}))
        .expect("net.state on the server");
    assert_eq!(served["role"], "server");
    assert!(
        served["url"]
            .as_str()
            .is_some_and(|url| url.starts_with("ws://127.0.0.1:")),
        "{served}"
    );
    assert_eq!(served["seats"][0]["seat"], 1);
    assert_eq!(served["seats"][0]["entities"][0], own.0);

    // A window that joined takes no world command itself, and none of the simulation's.
    for _ in 0..3 {
        both(&mut host, &mut guest);
    }
    let told = host.take_notices().join("\n");
    assert!(told.contains("Seat 1 joined as player"), "{told}");
    guest.key(Key::Restart, true);
    guest.frame(DT);
    let told = guest.take_notices().join("\n");
    assert!(told.contains("net.leave"), "{told}");
    assert_eq!(guest.joined_character(), Some(own), "still joined");
    // `net.join` again is refused while it is joined: one session at a time.
    let again = guest
        .host_mut()
        .execute("net.join", &json!({"url": "ws://127.0.0.1:1/"}))
        .expect_err("joined already");
    assert!(again.contains("net.join"), "{again}");

    // Leaving: each window plays its own world again.
    guest.leave().expect("net.leave");
    assert_eq!(guest.net_role(), None);
    assert_eq!(guest.joined_character(), None);
    assert!(
        guest.session().is_playing(),
        "its own world plays here again"
    );
    for _ in 0..30 {
        both(&mut host, &mut guest);
    }
    assert_eq!(
        host.host_mut().execute("net.state", &json!({})).unwrap()["seats"][0]["state"],
        "absent",
        "the server saw its seat go"
    );
    host.leave().expect("net.leave");
    assert_eq!(host.net_role(), None);
    assert_eq!(host.served_url(), None);
}

#[test]
fn a_joined_window_asks_the_server_and_gets_the_answer_on_its_channel() {
    let (mut host, mut guest, _own) = host_and_guest();
    for _ in 0..10 {
        both(&mut host, &mut guest);
    }
    // What is the player's own stays here: it runs at once, and nothing is sent.
    let own = guest
        .host_mut()
        .execute("hud.check", &json!({}))
        .expect("hud.check runs here");
    assert_ne!(own["sent"], true, "{own}");
    // A world command goes to the server: said at once, answered later on the channel.
    let asked = guest
        .host_mut()
        .execute("entity.add", &json!({"name": "Crate", "at": [62.0, 62.0]}))
        .expect("sent");
    assert_eq!(asked["sent"], true, "{asked}");
    let request = asked["request"].as_u64().expect("the request's number");
    let mut lines = Vec::new();
    for _ in 0..60 {
        both(&mut host, &mut guest);
        lines.extend(guest.take_net_lines());
        if !lines.is_empty() {
            break;
        }
    }
    let reply: Value = serde_json::from_str(&lines[0]).expect("a JSON line");
    assert_eq!(reply["net_reply"], request, "{reply}");
    // The seat is a player's: the server refuses a world command.
    assert_eq!(reply["ok"], false, "{reply}");
    assert!(
        reply["error"]
            .as_str()
            .is_some_and(|e| e.contains("game master")),
        "{reply}"
    );

    // Given the role, the same command runs on the server, and the guest's document follows.
    host.host_mut()
        .execute("net.role", &json!({"seat": 1, "role": "game_master"}))
        .expect("net.role");
    // The seat is told its role with the next packets; then the same command runs.
    let mut asked = None;
    let mut reply = None;
    for _ in 0..120 {
        both(&mut host, &mut guest);
        let state = guest
            .host_mut()
            .execute("net.state", &json!({}))
            .expect("net.state");
        if asked.is_none() && state["seat_role"] == "game_master" {
            let answer = guest
                .host_mut()
                .execute("entity.add", &json!({"name": "Crate", "at": [62.0, 62.0]}))
                .expect("sent");
            assert_eq!(answer["sent"], true, "{answer}");
            asked = Some(answer["request"].as_u64().expect("the request's number"));
        }
        for line in guest.take_net_lines() {
            let value: Value = serde_json::from_str(&line).expect("a JSON line");
            if value["net_reply"].as_u64() == asked && value["ok"] == true {
                reply = Some(value);
            }
        }
        if reply.is_some() {
            break;
        }
    }
    let reply = reply.unwrap_or_else(|| {
        panic!(
            "the server did not run it: state {} lines {:?}",
            guest.host_mut().execute("net.state", &json!({})).unwrap(),
            guest.take_net_lines()
        )
    });
    let id = gamecraft_world::EntityId(
        reply
            .pointer("/result/id")
            .and_then(Value::as_u64)
            .expect("the entity's id"),
    );
    assert!(
        host.session().current_world().entity(id).is_some(),
        "in the host's document"
    );
    for _ in 0..90 {
        both(&mut host, &mut guest);
    }
    assert!(
        guest.session().current_world().entity(id).is_some(),
        "the guest's document follows the server's"
    );

    // A server's own commands: `net.kick` sends the seat away, whose window sees its
    // connection end and leaves by itself.
    host.host_mut()
        .execute(
            "net.kick",
            &json!({"seat": 1, "reason": "the host said so"}),
        )
        .expect("net.kick");
    let mut left = false;
    for _ in 0..120 {
        both(&mut host, &mut guest);
        if guest.net_role().is_none() {
            left = true;
            break;
        }
    }
    assert!(
        left,
        "the window left when the server sent it away: state {:?} told {:?}",
        guest.host_mut().execute("net.state", &json!({})),
        guest.take_notices()
    );
    let told = guest.take_notices().join("\n");
    assert!(told.contains("left the network session"), "{told}");
    assert!(
        guest.session().is_playing(),
        "its own world plays here again"
    );
    host.leave().expect("net.leave");
}

#[test]
fn a_page_cannot_serve_and_a_window_in_no_session_refuses_what_needs_one() {
    let mut game = Game::new(world());
    let error = game
        .host_mut()
        .execute("net.leave", &json!({}))
        .expect_err("no session to leave");
    assert!(error.contains("net.leave"), "{error}");
    let error = game
        .host_mut()
        .execute("net.profile", &json!({}))
        .expect_err("no link to profile");
    assert!(error.contains("net.profile"), "{error}");
    let error = game
        .host_mut()
        .execute("net.role", &json!({"seat": 1, "role": "game_master"}))
        .expect_err("it serves none");
    assert!(error.contains("net.role"), "{error}");
    let error = game
        .join("http://127.0.0.1:7000/")
        .expect_err("not a WebSocket address");
    assert!(error.contains("url"), "{error}");
    assert_eq!(game.net_role(), None);
    assert!(game.net_brief().is_null());
    assert_eq!(game.served_url(), None);
}

/// The window's keys: F6 restarts nothing while the window is in a session.
#[test]
fn a_window_in_a_session_neither_restarts_pauses_saves_nor_loads() {
    let (mut host, mut guest, own) = host_and_guest();
    for key in [Key::QuickSave, Key::QuickLoad, Key::Pause] {
        guest.key(key, true);
        guest.key(key, false);
        guest.frame(DT);
    }
    let told = guest.take_notices().join("\n");
    assert!(told.contains("net.leave"), "{told}");
    assert!(!guest.is_paused(), "P paused nothing");
    assert_eq!(guest.joined_character(), Some(own));
    // The host neither: the simulation of a server is its seats'.
    assert_eq!(host.key(Key::Restart, true), None);
    host.frame(DT);
    assert!(
        host.take_notices()
            .iter()
            .any(|line| line.contains("net.leave"))
    );
    assert!(host.session().is_playing());
    // Left, the window restarts again as ever.
    guest.leave().unwrap();
    guest.key(Key::Restart, true);
    guest.key(Key::Restart, false);
    assert!(guest.session().is_playing());
    host.leave().unwrap();
}

#[test]
fn from_its_seat_on_the_window_plays_its_character_without_a_tick_without_a_world() {
    // A joining client first gets an edit that drops every moving entity of the document it
    // opened, and their records a tick later: from the tick the window has its seat it plays
    // the seat's character, and its simulation never stops in between.
    for _ in 0..20 {
        let (mut host, mut guest, own) = host_and_guest();
        for _ in 0..8 {
            both(&mut host, &mut guest);
            assert_eq!(guest.joined_character(), Some(own));
            assert_eq!(guest.player(), Some(own), "it plays its seat's character");
            assert!(guest.session().is_playing(), "its simulation goes on");
        }
        assert_eq!(guest.joined_character(), Some(own), "still joined");
    }
}

/// Copies what one side of a link wrote to the other, each piece after the pause from the
/// moment it came (a queue that paused once per piece would hold a burst back for as many
/// pauses as it has pieces).
fn carry(from: &mut TcpStream, mut to: TcpStream, delay: Duration) {
    let (due, owed) = std::sync::mpsc::channel::<(Vec<u8>, Instant)>();
    std::thread::spawn(move || {
        while let Ok((bytes, at)) = owed.recv() {
            std::thread::sleep(at.saturating_duration_since(Instant::now()));
            if to.write_all(&bytes).is_err() {
                return;
            }
        }
    });
    let mut buffer = [0u8; 16 * 1024];
    while let Ok(n) = from.read(&mut buffer)
        && n > 0
    {
        if due
            .send((buffer[..n].to_vec(), Instant::now() + delay))
            .is_err()
        {
            return;
        }
    }
}

/// A link that takes `delay` each way: a thread between a guest and the server at `url`
/// that hands each side what the other wrote after the pause. Answers with its own port, the
/// one the guest joins.
fn lagging_link(url: &str, delay: Duration) -> u16 {
    let server = url
        .trim_start_matches("ws://")
        .trim_end_matches('/')
        .to_string();
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port for the link");
    let port = listener.local_addr().expect("the link's address").port();
    std::thread::spawn(move || {
        for client in listener.incoming().flatten() {
            let Ok(upstream) = TcpStream::connect(&server) else {
                continue;
            };
            let _ = client.set_nodelay(true);
            let _ = upstream.set_nodelay(true);
            let (Ok(to_server), Ok(to_client)) = (upstream.try_clone(), client.try_clone()) else {
                continue;
            };
            let mut from_client = client;
            let mut from_server = upstream;
            std::thread::spawn(move || carry(&mut from_client, to_server, delay));
            std::thread::spawn(move || carry(&mut from_server, to_client, delay));
        }
    });
    port
}

/// Runs a frame of each window at the speed of the clock: over a link with latency a tick
/// must take its own time, or the latency counts for many ticks.
fn paced(host: &mut Game, guest: &mut Game) {
    host.frame(DT);
    guest.frame(DT);
    std::thread::sleep(Duration::from_secs_f64(DT));
}

/// A host at the speed of the clock, and a guest whose frame took ten ticks: a slow window,
/// on a weak device or with a stall, shows a tenth of the frames.
fn slow_guest(host: &mut Game, guest: &mut Game) {
    for _ in 0..10 {
        host.frame(DT);
    }
    guest.frame(10.0 * DT);
    std::thread::sleep(Duration::from_secs_f64(10.0 * DT));
}

/// A host serving its world and a guest seated in it over a link of ten ticks each way (166
/// ms).
fn seated_through_a_slow_link() -> (Game, Game, EntityId) {
    let mut host = Game::new(world());
    let url = host.serve(0).expect("the window serves its world");
    let port = lagging_link(&url, Duration::from_millis(166));
    let mut guest = Game::new(world());
    host.frame(DT);
    guest
        .join(&format!("ws://127.0.0.1:{port}/"))
        .expect("the window joins through the slow link");
    let mut own = None;
    for _ in 0..600 {
        paced(&mut host, &mut guest);
        if let Some(id) = guest.joined_character() {
            own = Some(id);
            break;
        }
    }
    let own = own.expect("the server gives the window a seat");
    for _ in 0..30 {
        paced(&mut host, &mut guest);
    }
    (host, guest, own)
}

/// The window estimates the server's tick from its last state packet and its own ticks
/// since, which is a trip behind the server when the packet took time: so its inputs are
/// stamped a round trip and two ticks ahead. With half a round trip every input came after
/// its tick, over a link of more than two ticks each way, and the server drops those without
/// a word: it took none.
#[test]
fn a_joined_window_stamps_its_inputs_to_arrive_in_time_over_a_slow_link() {
    // Ten ticks each way: more than the two the old half round trip covers.
    let (mut host, mut guest, own) = seated_through_a_slow_link();
    let profile = guest
        .host_mut()
        .execute("net.profile", &json!({}))
        .expect("net.profile");
    let round_trip = profile.pointer("/rtt_ms").and_then(Value::as_f64);
    assert!(
        round_trip.is_some_and(|ms| ms >= 250.0),
        "the round trip of the link is two trips of 166 ms: {profile}"
    );

    // W held: the server has the seat's inputs before their ticks, and walks the character.
    guest.key(Key::Forward, true);
    let start = shown(&host, own);
    for _ in 0..90 {
        paced(&mut host, &mut guest);
    }
    let state = host
        .host_mut()
        .execute("net.state", &json!({}))
        .expect("net.state on the server");
    let taken = state
        .pointer("/seats/0/inputs/taken")
        .and_then(Value::as_u64);
    let applied = state
        .pointer("/seats/0/inputs/applied")
        .and_then(Value::as_u64);
    assert!(
        taken > Some(0),
        "the server took none of the seat's inputs: {state}"
    );
    assert!(applied > Some(0), "{state}");
    let walked = shown(&host, own);
    assert!(
        apart(start, walked) > 1.0,
        "the character did not walk in the host's world: {start:?} to {walked:?}"
    );
    let seen = shown(&guest, own);
    assert!(
        apart(walked, seen) < 1.0,
        "the guest shows {seen:?}, the host has {walked:?}"
    );
    guest.key(Key::Forward, false);
    guest.leave().expect("net.leave");
    host.leave().expect("net.leave");
}

/// A window whose frames take ten ticks steps the ticks it missed, each with its input, and
/// its clock is the prediction's tick: so the server is given an input for every tick and
/// the round trip it measures is the link's. With the window's own joined ticks as its clock
/// (four a frame) the round trip counted a fifth of its ticks, the lead fell short, and the
/// ticks a long frame caught up went out without an input.
#[test]
fn a_joined_window_whose_frames_are_slow_still_drives_its_character() {
    let (mut host, mut guest, own) = seated_through_a_slow_link();
    guest.key(Key::Forward, true);
    let start = shown(&host, own);
    for _ in 0..30 {
        slow_guest(&mut host, &mut guest);
    }
    let state = host
        .host_mut()
        .execute("net.state", &json!({}))
        .expect("net.state on the server");
    let taken = state
        .pointer("/seats/0/inputs/taken")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let profile = guest
        .host_mut()
        .execute("net.profile", &json!({}))
        .expect("net.profile");
    // Three hundred ticks of walking: an input for most of them, not one a frame.
    assert!(
        taken >= 150,
        "the server took {taken} of about 300 ticks of inputs: {state}\n{profile}"
    );
    let walked = shown(&host, own);
    assert!(
        apart(start, walked) > 2.0,
        "the character did not walk in the host's world: {start:?} to {walked:?}"
    );
    let seen = shown(&guest, own);
    assert!(
        apart(walked, seen) < 1.0,
        "the guest shows {seen:?}, the host has {walked:?}"
    );
    // The clock is the prediction's tick: the round trip is at least the link's two trips of
    // 166 ms. Counting the window's joined ticks (four a frame) it came to 133 ms.
    assert!(
        profile
            .pointer("/rtt_ms")
            .and_then(Value::as_f64)
            .is_some_and(|ms| ms >= 200.0),
        "the round trip counted in the server's ticks: {profile}"
    );
    guest.key(Key::Forward, false);
    guest.leave().expect("net.leave");
    host.leave().expect("net.leave");
}
