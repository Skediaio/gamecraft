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
//! - Over a link that takes ten of the server's ticks each way, the inputs of a joined window
//!   reach the server before the tick they are stamped for, and a window whose frames are
//!   slow still drives its character: an input for every tick it catches up. The echo counts
//!   that round trip in the server's ticks, on the server and on the window alike.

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
use std::sync::Arc;
use std::sync::{Condvar, Mutex};
use std::time::Duration;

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

/// The server's clock as the test drives it, and what the link holds back until its time
/// came. The link below is timed in these ticks because the echo counts them: a tick of a
/// test on a busy machine is a frame's work and a tick's sleep, more than a tick's time, so
/// over a link of 332 ms a round trip crossed thirteen to sixteen ticks where twenty were
/// looked for.
#[derive(Clone, Default)]
struct Clock(Arc<(Mutex<u64>, Condvar)>);

impl Clock {
    /// The server is at `tick` from now on: said before the frame that steps to it, so that
    /// whatever that frame writes is timed at it.
    fn at(&self, tick: u64) {
        let (held, _) = &*self.0;
        let mut now = held.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if tick > *now {
            *now = tick;
        }
    }

    /// The tick the server is at.
    fn tick(&self) -> u64 {
        *self
            .0
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Lets go of what the link held whose time came: said where a tick of time follows,
    /// before either side reads again.
    fn release(&self) {
        let (held, tell) = &*self.0;
        let _held = held.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        tell.notify_all();
    }

    /// Waits until the server is at `tick` and what was held is let go.
    fn wait_for(&self, tick: u64) {
        let (held, tell) = &*self.0;
        let mut now = held.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        while *now < tick {
            now = tell
                .wait(now)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }
}

/// How long the slow link takes, each way: ticks of the server ([`Clock`]).
const LINK_TICKS: u64 = 10;

/// Copies what one side of a link wrote to the other, each piece once the server stepped
/// [`LINK_TICKS`] more than it had when the piece came (a queue that waited once per piece
/// would hold a burst back for as many pauses as it has pieces). The handshake goes at once:
/// it is no packet of the protocol, and no clock runs while the guest waits for it.
fn carry(from: &mut TcpStream, mut to: TcpStream, clock: Clock) {
    let mut held = to.try_clone().expect("the link's other end");
    let waiting = clock.clone();
    let (due, owed) = std::sync::mpsc::channel::<(Vec<u8>, u64)>();
    std::thread::spawn(move || {
        while let Ok((bytes, at)) = owed.recv() {
            waiting.wait_for(at);
            if held.write_all(&bytes).is_err() {
                return;
            }
        }
    });
    let mut buffer = [0u8; 16 * 1024];
    let mut shaking = true;
    while let Ok(n) = from.read(&mut buffer)
        && n > 0
    {
        if shaking {
            if to.write_all(&buffer[..n]).is_err() {
                return;
            }
            shaking = !buffer[..n].windows(4).any(|window| *window == *b"\r\n\r\n");
            continue;
        }
        let at = clock.tick().saturating_add(LINK_TICKS);
        if due.send((buffer[..n].to_vec(), at)).is_err() {
            return;
        }
    }
}

/// A link that takes [`LINK_TICKS`] of the server each way: a thread between a guest and the
/// server at `url` that hands each side what the other wrote once the server stepped that
/// many ticks since (`clock`). Answers with its own port, the one the guest joins.
fn lagging_link(url: &str, clock: &Clock) -> u16 {
    let clock = clock.clone();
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
            let (up, down) = (clock.clone(), clock.clone());
            std::thread::spawn(move || carry(&mut from_client, to_server, up));
            std::thread::spawn(move || carry(&mut from_server, to_client, down));
        }
    });
    port
}

/// A frame of the host, which steps a tick: the link's clock is at that tick before the
/// frame, so that whatever the frame writes is timed at it.
fn host_frame(host: &mut Game, clock: &Clock) {
    let tick = host
        .session()
        .live()
        .map_or(0, |sim| sim.tick())
        .saturating_add(1);
    clock.at(tick);
    host.frame(DT);
    assert_eq!(
        host.session().live().map(|sim| sim.tick()),
        Some(tick),
        "a frame of a serving window steps one tick"
    );
}

/// A frame of each window, a tick each: the guest's, then the host's, then what the link
/// held goes, and a tick of time before either reads again.
fn paced(host: &mut Game, guest: &mut Game, clock: &Clock) {
    guest.frame(DT);
    host_frame(host, clock);
    clock.release();
    std::thread::sleep(Duration::from_secs_f64(DT));
}

/// A host at the speed of the clock, and a guest whose frame took ten ticks: a slow window,
/// on a weak device or with a stall, shows a tenth of the frames.
fn slow_guest(host: &mut Game, guest: &mut Game, clock: &Clock) {
    guest.frame(10.0 * DT);
    for _ in 0..10 {
        host_frame(host, clock);
        clock.release();
        std::thread::sleep(Duration::from_secs_f64(DT));
    }
}

/// The ticks an echo counted, from the `rtt_ms` of `net.profile` and `net.state`: a count of
/// ticks, written as milliseconds at sixty a second.
fn ticks(ms: &Value) -> u64 {
    let ms = ms.as_u64().expect("a round trip was measured");
    ms.saturating_mul(u64::from(gamecraft_sim::TICK_HZ))
        .div_ceil(1000)
}

/// A host serving its world and a guest seated in it over a link of [`LINK_TICKS`] each way.
fn seated_through_a_slow_link() -> (Game, Game, EntityId, Clock) {
    let mut host = Game::new(world());
    let url = host.serve(0).expect("the window serves its world");
    let clock = Clock::default();
    let port = lagging_link(&url, &clock);
    let mut guest = Game::new(world());
    host.frame(DT);
    guest
        .join(&format!("ws://127.0.0.1:{port}/"))
        .expect("the window joins through the slow link");
    let mut own = None;
    for _ in 0..600 {
        paced(&mut host, &mut guest, &clock);
        if let Some(id) = guest.joined_character() {
            own = Some(id);
            break;
        }
    }
    let own = own.expect("the server gives the window a seat");
    for _ in 0..30 {
        paced(&mut host, &mut guest, &clock);
    }
    (host, guest, own, clock)
}

/// The window estimates the server's tick from its last state packet and its own ticks
/// since, which is a trip behind the server when the packet took time: so its inputs are
/// stamped a round trip and two ticks ahead. With half a round trip every input came after
/// its tick, over a link of more than two ticks each way, and the server drops those without
/// a word: it took none.
#[test]
fn a_joined_window_stamps_its_inputs_to_arrive_in_time_over_a_slow_link() {
    // Ten ticks each way: more than the two the old half round trip covers.
    let (mut host, mut guest, own, clock) = seated_through_a_slow_link();
    // The echo counts a round trip in the ticks of the clock it is asked on: the server's
    // own, and for the window the server's tick as its last session packet gave it. Ten
    // ticks there and ten back: the window counts twenty, give or take the three ticks the
    // server's clock packets are apart, and the server one more, which reads what came at
    // the tick it is about to step. A piece that misses its read waits a frame, so a few
    // more; fewer is a clock that counts fewer ticks than the server's.
    let profile = guest
        .host_mut()
        .execute("net.profile", &json!({}))
        .expect("net.profile");
    let state = host
        .host_mut()
        .execute("net.state", &json!({}))
        .expect("net.state on the server");
    let round_trip = 2 * LINK_TICKS;
    let (window, server) = (
        ticks(profile.pointer("/rtt_ms").unwrap_or(&Value::Null)),
        ticks(state.pointer("/seats/0/rtt_ms").unwrap_or(&Value::Null)),
    );
    assert!(
        (round_trip - 2..=round_trip + 10).contains(&window),
        "the window counted {window} ticks, not {round_trip}, over a link of {LINK_TICKS} \
         each way: {profile} {state}"
    );
    assert!(
        (round_trip + 1..=round_trip + 11).contains(&server),
        "the server counted {server} ticks, not {round_trip}, over a link of {LINK_TICKS} \
         each way: {state}"
    );

    // W held: the server has the seat's inputs before their ticks, and walks the character.
    guest.key(Key::Forward, true);
    let start = shown(&host, own);
    for _ in 0..90 {
        paced(&mut host, &mut guest, &clock);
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
/// its clock for its link is the server's tick: so the server is given an input for every
/// tick and the round trip it measures is the link's. With the window's own joined ticks as
/// its clock (four a frame) the round trip counted a fifth of the server's ticks, the lead
/// fell short, and the ticks a long frame caught up went out without an input.
#[test]
fn a_joined_window_whose_frames_are_slow_still_drives_its_character() {
    let (mut host, mut guest, own, clock) = seated_through_a_slow_link();
    guest.key(Key::Forward, true);
    let start = shown(&host, own);
    for _ in 0..30 {
        slow_guest(&mut host, &mut guest, &clock);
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
    // The window's clock is the server's tick as its last session packet gave it, the same
    // for every tick of a frame: the count is the server's ticks between the frame the
    // request went out in and the frame its answer was read in, three frames of ten, give or
    // take the three ticks the clock packets are apart. With the window's joined ticks as its
    // clock (four a frame) it counted twelve; at the tick of the frame before the answer
    // came, twenty-three; on the prediction's tick, which moves with the lead and the lead
    // with the count, twenty-four to thirty-six by turns.
    let counted = ticks(profile.pointer("/rtt_ms").unwrap_or(&Value::Null));
    assert!(
        counted >= 3 * LINK_TICKS - 3,
        "the window counted {counted} ticks of a round trip of three frames: {profile}"
    );
    guest.key(Key::Forward, false);
    guest.leave().expect("net.leave");
    host.leave().expect("net.leave");
}
