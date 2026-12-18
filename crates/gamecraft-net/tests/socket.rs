//! The native socket (`gamecraft_net::socket`) and the server over it
//! (`gamecraft_net::serve`): real connections on this machine's loopback interface, one
//! thread reading each, with the host's thread pumping the session as the command line, the
//! window and the MCP server do (`docs/design/networking.md`, *Transport*). The packets and
//! the states are the pure session's, pinned elsewhere; what is shown here is that they
//! cross a socket, that both ends count what crossed, that the round trip is measured, and
//! that a connection's end is seen.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use gamecraft_engine::Session;
use gamecraft_net::link::Link;
use gamecraft_net::{
    ClientId, ClientState, Echo, Exact, Hello, NetClient, Predictor, Role, Serving, SocketLink,
    identity,
};
use gamecraft_world::{Character, Component, EntityDraft, EntityId, Terrain, TerrainSource, World};
use serde_json::{Map, Value, json};

/// How far ahead of the server's tick the clients stamp their inputs: the loopback's latency
/// (nothing) and four ticks, as the session's tests do.
const LEAD: u64 = 4;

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

struct Peer {
    link: SocketLink,
    client: NetClient,
    predictor: Option<Predictor>,
    /// The inputs it sent, by the tick they are for.
    sent: BTreeMap<u64, Map<String, Value>>,
    last_exact: Option<(u64, Exact)>,
    version: u64,
    /// The first tick it was seated.
    seated_at: Option<u64>,
}

fn peer(url: &str, name: &str, world: &World, seed: u64) -> Peer {
    let hello = Hello {
        fingerprint: identity::fingerprint(world),
        engine: identity::engine(),
        target: "native".to_string(),
        name: name.to_string(),
        role: Role::Player,
        token: 0,
    };
    Peer {
        link: SocketLink::connect(url, seed).expect("a connection"),
        client: NetClient::new(hello, world.clone()).expect("a client"),
        predictor: None,
        sent: BTreeMap::new(),
        last_exact: None,
        version: 0,
        seated_at: None,
    }
}

fn walk(yaw_deg: f64) -> Map<String, Value> {
    let mut input = Map::new();
    input.insert("forward".to_string(), json!(1.0));
    input.insert("yaw_deg".to_string(), json!(yaw_deg));
    input
}

/// One tick of a peer, at its tick `now`: what arrived, its prediction, and its input `input`
/// stamped for `now + LEAD`. A client that is not seated yet still sends: its hello.
fn tick(peer: &mut Peer, now: u64, input: Option<Map<String, Value>>) {
    while let Some(frame) = peer.link.receive(now) {
        peer.client
            .receive(&frame)
            .expect("a packet of this protocol");
    }
    let _ = peer.client.take_replies();
    let _ = peer.client.take_events();
    let _ = peer.client.take_notices();
    if peer.client.state() == ClientState::Seated && peer.seated_at.is_none() {
        peer.seated_at = Some(now);
    }
    predict(peer, now, input.as_ref());
    let stamped = input.as_ref().map(|input| (now + LEAD, input));
    if let Some((t, input)) = stamped {
        peer.sent.insert(t, input.clone());
    }
    for frame in peer.client.send(now, stamped).expect("packets") {
        peer.link.send(now, frame).expect("a write");
    }
}

/// A seated peer's prediction: reconciled with the server's states that arrived, started or
/// restarted over its world, and one tick further.
fn predict(peer: &mut Peer, now: u64, input: Option<&Map<String, Value>>) {
    if peer.client.state() != ClientState::Seated {
        return;
    }
    let Some(&own) = peer.client.welcome().and_then(|w| w.owned.first()) else {
        return;
    };
    for (id, at, exact) in peer.client.take_owner_states() {
        if id == own {
            peer.last_exact = Some((at, exact));
            if let Some(p) = peer.predictor.as_mut() {
                p.reconcile(at, &exact).expect("a reconciliation");
            }
        }
    }
    let render = peer.client.render_tick();
    let timeline = peer.client.timeline();
    let proxies: Vec<(EntityId, gamecraft_net::Pose)> = timeline
        .entities()
        .filter_map(|id| Some((id, timeline.pose(id, render)?)))
        .collect();
    let version = peer.client.world_version();
    if peer.predictor.is_none() {
        let Some((at, exact)) = peer.last_exact else {
            return;
        };
        let mut p = Predictor::start(
            peer.client.shown_world(),
            own,
            at,
            &exact,
            peer.sent.get(&at),
        )
        .expect("a predictor");
        for t in at + 1..now {
            p.predict(t, peer.sent.get(&t), proxies.clone())
                .expect("a tick");
        }
        peer.predictor = Some(p);
        peer.version = version;
    } else if version != peer.version {
        if let (Some(p), Some((at, exact))) = (peer.predictor.as_mut(), peer.last_exact) {
            p.restart(peer.client.shown_world(), at, &exact)
                .expect("a restart");
        }
        peer.version = version;
    }
    if let Some(p) = peer.predictor.as_mut()
        && now > p.tick()
    {
        p.predict(now, input, proxies).expect("a tick");
    }
}

fn position(world: &World, id: EntityId) -> Option<[f64; 3]> {
    world.entity(id).map(|e| e.position)
}

#[test]
fn a_packet_travels_a_socket_both_ways_and_its_end_is_seen() {
    let listener = gamecraft_net::Listener::bind("127.0.0.1:0").expect("a listener");
    let url = listener.url();
    let mut client = SocketLink::connect(&url, 7).expect("a connection");
    let mut listener = listener;
    let mut server = None;
    for _ in 0..200 {
        server = listener.accept();
        if server.is_some() {
            break;
        }
        settle();
    }
    let (id, mut server) = server.expect("the server takes the connection");
    assert_eq!(id, ClientId(1));
    assert!(!client.closed() && !server.closed());

    let hello = Hello {
        fingerprint: 1,
        engine: "e".to_string(),
        target: "native".to_string(),
        name: "One".to_string(),
        role: Role::Player,
        token: 0,
    };
    client
        .send(0, hello.encode().expect("a hello"))
        .expect("a write");
    let arrived = |end: &mut SocketLink| {
        for _ in 0..500 {
            if let Some(packet) = end.receive(0) {
                return Some(packet);
            }
            settle();
        }
        None
    };
    let packet = arrived(&mut server).expect("the hello crossed");
    assert_eq!(Hello::decode(&packet), Ok(hello));
    assert_eq!(server.counters().packets_received, 1);
    assert_eq!(server.counters().bytes_received, packet.len() as u64);

    // The server's echo request is answered by the client's echo, and the server measures
    // the round trip; the client's own request is answered the same way.
    let mut server_echo = Echo::default();
    let mut client_echo = Echo::default();
    let request = server_echo.outgoing(0);
    assert_eq!(request.len(), 1);
    server.send(0, request[0].clone()).expect("a write");
    let back = arrived(&mut client).expect("the echo crossed");
    assert!(!client_echo.arrived(&back, 0), "a request measures nothing");
    let answer = client_echo.take_answer(1).expect("an answer");
    client.send(0, answer).expect("the answer");
    let answer = arrived(&mut server).expect("the answer crossed");
    assert!(server_echo.arrived(&answer, 3));
    assert_eq!(server_echo.rtt_ticks(), Some(3));
    assert!(server_echo.request(3).is_none());
    assert_eq!(server_echo.counts(), (1, 1, 0));
    assert_eq!(client_echo.counts(), (0, 0, 1));
    // The pong the server answered a ping with is not a packet.
    assert_eq!(
        (
            server.counters().packets_sent,
            server.counters().packets_received
        ),
        (1, 2)
    );
    assert_eq!(
        (
            client.counters().packets_sent,
            client.counters().packets_received
        ),
        (2, 1)
    );

    // A frame too large is refused, not sent.
    let error = client
        .send(0, vec![0; gamecraft_net::MAX_PACKET_BYTES + 1])
        .expect_err("too large");
    assert!(error.to_string().contains("above the cap"), "{error}");
    assert!(
        !client.closed(),
        "a packet that was not sent closes nothing"
    );

    // One end closes: the other sees it.
    client.close();
    assert!(client.closed());
    let mut saw_closed = false;
    for _ in 0..500 {
        server.receive(0);
        if server.closed() {
            saw_closed = true;
            break;
        }
        settle();
    }
    assert!(saw_closed, "the server's end sees the client's close");
    let error = client.send(0, vec![1, 2]).expect_err("closed");
    assert!(error.to_string().contains("closed"), "{error}");
}

#[test]
fn two_clients_join_a_served_world_over_sockets_walk_and_see_each_other() {
    let world = world();
    let mut session = Session::new(world.clone());
    session.run("sim.start", &json!({})).expect("it plays");
    let mut serving = Serving::bind("127.0.0.1:0", 0, session.document()).expect("a server");
    let url = serving.url();
    let mut scouts = peer(&url, "North", &world, 11);
    let mut keepers = peer(&url, "South", &world, 12);
    settle();
    settle();

    let mut now = 0;
    let (north, south) = loop {
        now += 1;
        let events = serving.before_tick(now, &mut session);
        for event in &events {
            println!("tick {now}: {event:?}");
        }
        session
            .run("sim.step", &json!({"ticks": 1}))
            .expect("a step");
        assert!(serving.after_tick(now, &mut session));
        settle();
        let walking = |p: &Peer| p.seated_at.is_some_and(|at| now > at + 5);
        let (input_north, input_south) = if walking(&scouts) && walking(&keepers) {
            (Some(walk(0.0)), Some(walk(180.0)))
        } else {
            (None, None)
        };
        tick(&mut scouts, now, input_north);
        tick(&mut keepers, now, input_south);
        settle();
        if let (Some(north), Some(south)) = (
            scouts.client.welcome().map(|w| w.owned[0]),
            keepers.client.welcome().map(|w| w.owned[0]),
        ) {
            break (north, south);
        }
        assert!(now < 200, "not seated after 200 ticks");
    };
    // Both walk for four seconds.
    for _ in 0..240 {
        now += 1;
        serving.before_tick(now, &mut session);
        session
            .run("sim.step", &json!({"ticks": 1}))
            .expect("a step");
        assert!(serving.after_tick(now, &mut session));
        settle();
        tick(&mut scouts, now, Some(walk(0.0)));
        tick(&mut keepers, now, Some(walk(180.0)));
        settle();
    }
    assert_eq!(scouts.client.state(), ClientState::Seated);
    assert_eq!(keepers.client.state(), ClientState::Seated);
    assert_ne!(north, south, "each plays its own character");
    let shown = session.current_world();
    let start = world.entity(north).map(|e| e.position).unwrap_or([0.0; 3]);
    let end = position(shown, north).expect("the character is there");
    let walked = start[2] - end[2];
    println!("north walked {walked:.2} m; server at {end:?}");
    assert!(walked.abs() > 1.0, "north walked about: {walked}");
    let start = world.entity(south).map(|e| e.position).unwrap_or([0.0; 3]);
    let end = position(shown, south).expect("the character is there");
    let walked = start[2] - end[2];
    assert!(walked.abs() > 1.0, "south walked about: {walked}");

    // Each sees the other where the server has them.
    let seen = [
        (
            "north",
            scouts
                .client
                .shown_world()
                .entity(south)
                .map(|e| e.position),
            south,
        ),
        (
            "south",
            keepers
                .client
                .shown_world()
                .entity(north)
                .map(|e| e.position),
            north,
        ),
    ];
    for (who, seen, other) in seen {
        let there = position(session.current_world(), other).expect("there");
        let seen = seen.expect("seen");
        println!(
            "{who} holds the other at {seen:?}; the server has them at {there:?}; the \
             document says {:?}",
            scouts.client.world().entity(other).map(|e| e.position)
        );
        let d = (0..3)
            .map(|i| there[i] - seen[i])
            .map(|d| d * d)
            .sum::<f64>()
            .sqrt();
        println!("{who} sees the other {d:.2} m from where the server has them");
        assert!(d < 0.6, "{who} sees the other {d:.2} m off");
    }
    // The round trip was measured on both sides, and what crossed was counted.
    let state = serving.state_json();
    println!("{}", Value::to_string(&state));
    assert_eq!(state["seats"].as_array().map(Vec::len), Some(2));
    for seat in state["seats"].as_array().into_iter().flatten() {
        assert_eq!(seat["state"], "connected");
        assert!(
            seat["rtt_ms"].is_u64(),
            "a seat's round trip was measured: {}",
            seat["rtt_ms"]
        );
        assert!(seat["link"]["packets_sent"].as_u64() > Some(100));
        assert!(seat["link"]["packets_received"].as_u64() > Some(50));
    }
    for p in [&scouts, &keepers] {
        let state = p.client.state_json();
        assert!(state["rtt_ms"].is_u64(), "{}", state["rtt_ms"]);
        // Every request came back but the last, still on its way: a loopback's round trip.
        let sent = state["echoes"]["sent"].as_u64().unwrap_or(0);
        let measured = state["echoes"]["measured"].as_u64().unwrap_or(0);
        assert!(sent == measured || sent == measured + 1, "{state}");
        assert!(measured >= 7, "{state}");
        assert!(p.link.counters().packets_sent > 100);
        assert!(p.link.counters().packets_received > 100);
    }
    assert!(serving.counters().packets_sent > 200);
    let stats = scouts
        .predictor
        .as_ref()
        .map(|p| *p.stats())
        .unwrap_or_default();
    println!("north's prediction: {stats:?}");
    assert!(stats.predicted > 150);

    // One leaves: its seat goes absent once the server notices the silence.
    scouts.link.close();
    let mut absent = false;
    for _ in 0..40 {
        now += 1;
        serving.before_tick(now, &mut session);
        session
            .run("sim.step", &json!({"ticks": 1}))
            .expect("a step");
        serving.after_tick(now, &mut session);
        tick(&mut keepers, now, None);
        settle();
        if serving
            .net()
            .seats()
            .iter()
            .any(|(id, _, state, _)| *id == 1 && *state == gamecraft_net::SeatState::Absent)
        {
            absent = true;
        }
    }
    assert!(
        absent,
        "a closed socket makes an absent seat: {:?}",
        serving.net().seats()
    );

    // The server stops: its sockets close with it.
    let url = serving.url();
    drop(serving);
    let mut closed = false;
    for _ in 0..500 {
        keepers.link.receive(now);
        if keepers.link.closed() {
            closed = true;
            break;
        }
        settle();
    }
    assert!(closed, "the client sees the server go");
    // ...and the port is free again.
    let authority = url.trim_start_matches("ws://").trim_end_matches('/');
    let mut free = false;
    for _ in 0..500 {
        if TcpStream::connect(authority).is_err() {
            free = true;
            break;
        }
        settle();
    }
    assert!(free, "the listening socket closed with the server");
}

/// A seat the server lets go, because it was not heard from for `timeout_ticks`, has its
/// socket closed by the server, saying why: before, the server forgot the connection and left
/// the socket open, and a page blocked in a long frame (a software adapter's shader
/// compilation) went on sending into nothing, its clock frozen, told nothing
/// (`docs/design/networking.md`, *As built: the example in two pages and a window*).
#[test]
fn a_seat_not_heard_from_is_let_go_and_its_socket_is_closed() {
    let world = world();
    let mut session = Session::new(world.clone());
    session.run("sim.start", &json!({})).expect("it plays");
    let mut serving = Serving::bind("127.0.0.1:0", 0, session.document()).expect("a server");
    let timeout = serving.net().config().timeout_ticks;
    let url = serving.url();
    let mut keeper = peer(&url, "South", &world, 12);
    settle();
    settle();

    let mut now = 0;
    let seated_at = loop {
        now += 1;
        serving.before_tick(now, &mut session);
        session
            .run("sim.step", &json!({"ticks": 1}))
            .expect("a step");
        assert!(serving.after_tick(now, &mut session));
        tick(&mut keeper, now, None);
        settle();
        if keeper.client.state() == ClientState::Seated {
            break now;
        }
        assert!(now < 200, "not seated after 200 ticks");
    };
    assert_eq!(serving.connections(), 1);

    // Then the seat is silent: it reads, but sends nothing, as a page whose main thread is
    // busy in one long frame.
    let mut absent_at = None;
    let mut closed_at = None;
    while now < seated_at + timeout + 120 {
        now += 1;
        serving.before_tick(now, &mut session);
        session
            .run("sim.step", &json!({"ticks": 1}))
            .expect("a step");
        assert!(serving.after_tick(now, &mut session));
        keeper.link.receive(now);
        settle();
        let absent = serving
            .net()
            .seats()
            .iter()
            .any(|(id, _, state, _)| *id == 1 && *state == gamecraft_net::SeatState::Absent);
        if absent && absent_at.is_none() {
            absent_at = Some(now);
        }
        for _ in 0..20 {
            if keeper.link.closed() {
                break;
            }
            keeper.link.receive(now);
            settle();
        }
        if keeper.link.closed() && closed_at.is_none() {
            closed_at = Some(now);
            break;
        }
    }
    let absent_at = absent_at.unwrap_or_else(|| panic!("not absent: {:?}", serving.net().seats()));
    assert!(
        absent_at > seated_at + timeout - 2,
        "absent at {absent_at}, seated {seated_at}, timeout {timeout}"
    );
    let closed_at = closed_at.unwrap_or_else(|| {
        panic!(
            "the server left the silent seat's socket open: {:?}",
            serving.net().seats()
        )
    });
    assert!(
        closed_at <= absent_at + 2,
        "closed at {closed_at}, absent at {absent_at}"
    );
    // The server said why, as the page reads it too: code 1000 and the reason.
    assert_eq!(
        keeper.link.ending(),
        Some(gamecraft_net::Ending::Closed(Some((
            1000,
            format!("the server let this seat go: it was not heard from for {timeout} ticks")
        ))))
    );
    // Its socket is gone from the server's, and it does not come back on its own.
    assert_eq!(serving.connections(), 0);
    assert!(!keeper.link.receive(now).is_some());
}

#[test]
fn a_plain_http_request_is_answered_400_and_a_client_of_another_world_is_refused() {
    let world = world();
    let mut session = Session::new(world.clone());
    session.run("sim.start", &json!({})).expect("it plays");
    let mut serving = Serving::bind("127.0.0.1:0", 0, session.document()).expect("a server");
    let url = serving.url();
    let authority = url.trim_start_matches("ws://").trim_end_matches('/');
    settle();
    settle();

    let mut plain = TcpStream::connect(authority).expect("a connection");
    plain
        .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .expect("a request");
    let mut answer = Vec::new();
    let _ = plain.read_to_end(&mut answer);
    let answer = String::from_utf8_lossy(&answer).to_string();
    assert!(answer.starts_with("HTTP/1.1 400"), "{answer}");

    let mut other = peer(&url, "Elsewhere", &World::new("Another world", 99), 13);
    let mut stranger = peer(&url, "Native", &world, 14);
    let mut now = 0;
    let mut refused = false;
    for _ in 0..60 {
        now += 1;
        serving.before_tick(now, &mut session);
        session
            .run("sim.step", &json!({"ticks": 1}))
            .expect("a step");
        serving.after_tick(now, &mut session);
        settle();
        tick(&mut other, now, None);
        tick(&mut stranger, now, None);
        settle();
        if other.client.state() == ClientState::Refused {
            refused = true;
        }
    }
    assert!(refused, "{:?}", other.client.state());
    let refusal = other.client.refusal().unwrap_or_default();
    assert!(refusal.contains("fingerprint"), "{refusal}");
    assert_eq!(stranger.client.state(), ClientState::Seated);
    assert_eq!(
        serving.state_json()["seats"].as_array().map(Vec::len),
        Some(1)
    );
}
