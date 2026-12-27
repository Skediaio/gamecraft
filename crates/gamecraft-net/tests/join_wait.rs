//! A join that nobody answers, and one that is seated and then left waiting
//! (`docs/design/networking.md`, *The handshake*): the client's two limits
//! ([`gamecraft_net::Patience`]), counted in the ticks its host steps it, and what it says
//! when it gives up.
//!
//! Its oracles: a hello nobody answers ends at its limit, with a sentence that names the
//! wait, how long it took and what to try, in `net.state`; a client the server seated and
//! then left without a state ends the same way, and a part of the document that comes starts
//! that wait afresh; a server that sends its document slowly, for longer than the limit, is
//! joined; over a link that loses three frames in ten a client is seated well within its
//! patience; and a patience outside its range is an error that names its field.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::Session;
use gamecraft_net::reliable::Outbox;
use gamecraft_net::{
    ClientId, ClientState, Event, Hello, Link, Loopback, Message, NetClient, NetError, NetServer,
    Patience, Profile, Refusal, Role, ServerConfig, SessionConfig, SessionPacket, Welcome, capture,
};
use gamecraft_world::{
    Character, Component, Entity, EntityDraft, EntityId, Terrain, TerrainSource, World,
};
use serde_json::{Value, json};

const FINGERPRINT: u64 = 0x005e_ed0f_9a3e;
const ENGINE: &str = "test-engine";
/// A link of three ticks each way.
const LATENCY: u64 = 3;

/// Flat land with two characters, a crate, and `boxes` more boxes: the characters are what
/// a seat plays, the boxes are a document to send. They stand within twenty metres of the
/// first character, for a seat is sent the records of its cells alone
/// (`gamecraft_net::resident`).
fn world(boxes: u32) -> (World, [EntityId; 2]) {
    let mut world = World::new("join", 7);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let mut add = |name: &str, position: [f64; 3], components: Vec<Component>| {
        world
            .add_entity(EntityDraft {
                name: name.to_string(),
                position,
                components,
                ..EntityDraft::default()
            })
            .unwrap()
    };
    let character = || vec![Component::Character(Character::default())];
    let ids = [
        add("first", [60.0, 0.0, 60.0], character()),
        add("second", [70.0, 0.0, 60.0], character()),
    ];
    add("crate", [64.0, 0.0, 70.0], Vec::new());
    for i in 0..boxes {
        add(
            &format!("box{i}"),
            [50.0 + f64::from(i % 20), 0.0, 50.0 + f64::from(i / 20)],
            Vec::new(),
        );
    }
    (world, ids)
}

fn hello(name: &str, token: u64) -> Hello {
    Hello {
        fingerprint: FINGERPRINT,
        engine: ENGINE.to_string(),
        target: "native".to_string(),
        name: name.to_string(),
        role: Role::Player,
        token,
    }
}

fn session_config() -> SessionConfig {
    SessionConfig {
        fingerprint: FINGERPRINT,
        engine: ENGINE.to_string(),
        ..SessionConfig::default()
    }
}

fn clean() -> Profile {
    Profile {
        latency_ticks: u32::try_from(LATENCY).unwrap(),
        ..Profile::default()
    }
}

/// The server's host: the engine's session and the network session.
struct Host {
    session: Session,
    net: NetServer,
    /// The seats that joined, with what they play.
    joined: Vec<(u32, Vec<EntityId>)>,
}

impl Host {
    fn new(world: World, config: SessionConfig) -> Host {
        Self::over(world, config, None)
    }

    /// A host whose world plays on from a document that differs from `base` already: what
    /// the server's stream sends a joining client is the difference between the two.
    fn over(world: World, config: SessionConfig, base: Option<World>) -> Host {
        let document = base.unwrap_or_else(|| world.clone());
        let mut session = Session::new(world);
        session.run("sim.start", &json!({})).unwrap();
        let net = NetServer::new(config, ServerConfig::default(), &document).unwrap();
        Host {
            session,
            net,
            joined: Vec::new(),
        }
    }

    /// One tick of a host that goes on: what came is read when `reads`, the seats' requests
    /// and inputs run, the world steps, and what is due goes out when `writes`.
    fn tick(&mut self, sides: &mut [&mut Side], now: u64, reads: bool, writes: bool) {
        if reads {
            for side in sides.iter_mut() {
                while let Some(frame) = side.up.receive(now) {
                    self.net
                        .receive(now, side.conn, &frame, self.session.current_world())
                        .unwrap();
                }
            }
            for event in self.net.run_requests(now, &mut self.session) {
                if let Event::Joined { seat, owned, .. } = event {
                    self.joined.push((seat, owned));
                }
            }
            for (_seat, entity, input) in self.net.take_inputs(now) {
                let mut params = input;
                params.insert("entity".to_string(), json!(entity.0));
                self.session
                    .run("sim.input", &Value::Object(params))
                    .unwrap();
            }
        }
        self.session.run("sim.step", &json!({"ticks": 1})).unwrap();
        self.net.note_messages(now, &self.session);
        let replicas = capture(self.session.live().unwrap());
        if writes {
            for (conn, frame) in self.net.send(now, self.session.current_world(), &replicas) {
                if let Some(side) = sides.iter_mut().find(|side| side.conn == conn) {
                    side.down.send(now, frame).unwrap();
                }
            }
        }
    }

    /// Whether the client holds every entity of the server's world that does not move as the
    /// server has it.
    fn document_equal(&self, client: &NetClient) -> bool {
        self.session
            .current_world()
            .entities()
            .filter(|e| e.character().is_none())
            .all(|e| client.world().entity(e.id) == Some(e))
    }
}

/// A client with its two links to the host.
struct Side {
    conn: ClientId,
    client: NetClient,
    down: Loopback,
    up: Loopback,
}

impl Side {
    fn new(conn: u32, client: NetClient, profile: Profile, seed: u64) -> Side {
        Side {
            conn: ClientId(conn),
            client,
            down: Loopback::new(profile, seed),
            up: Loopback::new(profile, seed + 100),
        }
    }

    /// One tick of the client's host: what came is read, then what is due goes out.
    fn step(&mut self, now: u64) {
        while let Some(frame) = self.down.receive(now) {
            self.client.receive(&frame).unwrap();
        }
        for frame in self.client.send(now, None).unwrap() {
            self.up.send(now, frame).unwrap();
        }
    }
}

/// Steps the client's host alone, with nobody at the other end reading or writing: a server
/// that is not there. Answers each state with the tick at which it was first seen, in order.
fn step_alone(side: &mut Side, ticks: std::ops::RangeInclusive<u64>) -> Vec<(ClientState, u64)> {
    let mut seen = Vec::new();
    for now in ticks {
        side.step(now);
        if !seen.iter().any(|(state, _)| *state == side.client.state()) {
            seen.push((side.client.state(), now));
        }
    }
    seen
}

/// The tick at which `seen` first saw `state`.
fn first_seen(seen: &[(ClientState, u64)], state: ClientState) -> Option<u64> {
    seen.iter().find(|(s, _)| *s == state).map(|(_, at)| *at)
}

fn patience(hello_ticks: u64, first_state_ticks: u64) -> Patience {
    Patience {
        hello_ticks,
        first_state_ticks,
    }
}

#[test]
fn a_hello_nobody_answers_ends_at_its_limit_with_a_sentence() {
    let (world, _) = world(0);
    let mut side = Side::new(
        1,
        NetClient::new(hello("ana", 0), world.clone()).unwrap(),
        clean(),
        1,
    );
    side.client.set_patience(patience(120, 50)).unwrap();
    // A hello goes out at once, and again every thirty ticks.
    side.step(0);
    side.step(1);
    assert_eq!(side.up.stats().sent, 1, "one hello so far");
    let seen = step_alone(&mut side, 2..=130);
    assert_eq!(
        first_seen(&seen, ClientState::TimedOut),
        Some(120),
        "it gives up at its limit: {seen:?}"
    );
    // Four hellos went out (ticks 0, 30, 60 and 90) and nothing once it gave up.
    assert_eq!(side.up.stats().sent, 4);
    let state = side.client.state_json();
    assert_eq!(state["state"], json!("timed_out"));
    assert_eq!(state["refusal"], json!(null), "the server said nothing");
    assert_eq!(state["waited_ticks"], json!(120));
    assert_eq!(
        state["patience"],
        json!({"hello_ticks": 120, "first_state_ticks": 50})
    );
    let why = side.client.timeout().unwrap().to_string();
    assert_eq!(state["timeout"], json!(why));
    for said in ["hello", "120 ticks", "2 s", "join again"] {
        assert!(why.contains(said), "{said} is not in: {why}");
    }
    assert!(!why.contains("seat"), "it was never seated: {why}");
    // It stays ended: a welcome that comes late is nothing, and nothing goes out.
    let late = Welcome {
        seat: 1,
        token: 7,
        tick: 200,
        send_every_ticks: 3,
        role: Role::Player,
        owned: vec![EntityId(1)],
    };
    side.client.receive(&late.encode().unwrap()).unwrap();
    assert_eq!(side.client.state(), ClientState::TimedOut);
    assert!(side.client.welcome().is_none());
    for now in 131..=400 {
        side.step(now);
    }
    assert_eq!(side.up.stats().sent, 4, "nothing goes out once it ended");

    // One tick less is not the limit: at 119 it waited 119 (its wait began at its first
    // step, tick 0), and it is still connecting.
    let mut patient = Side::new(
        1,
        NetClient::new(hello("ben", 0), world).unwrap(),
        clean(),
        2,
    );
    patient.client.set_patience(patience(120, 50)).unwrap();
    let seen = step_alone(&mut patient, 0..=119);
    assert_eq!(
        seen.iter().map(|(state, _)| *state).collect::<Vec<_>>(),
        vec![ClientState::Connecting]
    );
    assert_eq!(patient.client.state_json()["waited_ticks"], json!(119));
    patient.step(120);
    assert_eq!(patient.client.state(), ClientState::TimedOut);
}

#[test]
fn a_client_seated_by_a_host_that_then_falls_silent_ends_at_its_limit_with_a_sentence() {
    let (world, ids) = world(0);
    let mut host = Host::new(world.clone(), session_config());
    let mut side = Side::new(
        1,
        NetClient::new(hello("ana", 0), world).unwrap(),
        clean(),
        1,
    );
    side.client.set_patience(patience(600, 100)).unwrap();
    host.net.connect(side.conn).unwrap();
    // The hello goes out at the first step and reaches the server at tick LATENCY; the
    // server answers at once: a welcome, and with it the seat's first session packet. Then
    // it falls silent, and of that answer only the welcome still arrives.
    side.step(0);
    for now in 1..=LATENCY {
        host.tick(&mut [&mut side], now, true, true);
        side.step(now);
    }
    let seated_at = 2 * LATENCY;
    let mut welcome = None;
    let mut others = 0;
    while let Some(frame) = side.down.receive(u64::MAX) {
        if Welcome::decode(&frame).is_ok() {
            welcome = Some(frame);
        } else {
            others += 1;
        }
    }
    assert!(others > 0, "the server said more than its welcome");
    for now in (LATENCY + 1)..seated_at {
        side.step(now);
        assert_eq!(side.client.state(), ClientState::Connecting, "at {now}");
    }
    side.client
        .receive(&welcome.expect("the server welcomed it"))
        .unwrap();
    side.step(seated_at);
    assert_eq!(side.client.state(), ClientState::Seated, "the welcome came");
    assert_eq!(
        side.client.welcome().map(|w| w.owned.clone()),
        Some(vec![ids[0]])
    );
    assert!(side.client.clock().is_none(), "but no state yet");
    assert_eq!(side.client.timeout(), None);
    // Seated, and nothing more comes: the wait for the first state began at this step.
    assert_eq!(side.client.state_json()["waited_ticks"], json!(0));
    let mut gave_up = None;
    let mut acks = 0;
    for now in (seated_at + 1)..=(seated_at + 100) {
        side.step(now);
        if side.client.state() == ClientState::TimedOut {
            gave_up = Some(now);
            break;
        }
        acks = side.up.stats().sent;
    }
    assert_eq!(
        gave_up,
        Some(seated_at + 100),
        "a hundred ticks after the welcome, not one sooner"
    );
    assert!(acks >= 1, "it acknowledged meanwhile");
    let state = side.client.state_json();
    assert_eq!(state["state"], json!("timed_out"));
    let why = side.client.timeout().unwrap().to_string();
    assert_eq!(state["timeout"], json!(why));
    for said in ["seat 1", "no state", "100 ticks", "net.leave"] {
        assert!(why.contains(said), "{said} is not in: {why}");
    }
    assert!(!why.contains("hello"), "its hello was answered: {why}");
    // The seat is still known: its token returns a window to it.
    assert!(side.client.welcome().is_some());
    // And nothing goes out from then on.
    let sent = side.up.stats().sent;
    for now in (seated_at + 101)..=(seated_at + 300) {
        side.step(now);
    }
    assert_eq!(side.up.stats().sent, sent);
}

#[test]
fn a_part_of_the_document_that_comes_starts_the_wait_for_the_first_state_afresh() {
    let (world, _) = world(0);
    let mut side = Side::new(
        1,
        NetClient::new(hello("ana", 0), world).unwrap(),
        clean(),
        1,
    );
    side.client.set_patience(patience(600, 100)).unwrap();
    let welcome = Welcome {
        seat: 1,
        token: 7,
        tick: 4,
        send_every_ticks: 3,
        role: Role::Player,
        owned: vec![EntityId(1)],
    };
    // A server whose session packets carry no clock yet, each with a part of the document:
    // slower than the limit altogether, but never silent for the limit.
    let mut outbox = Outbox::new();
    let part = |outbox: &mut Outbox, records: Vec<(EntityId, Option<Entity>)>| {
        outbox
            .push(&Message::Records(records).encode().unwrap())
            .unwrap();
        let units = outbox.due(0, 12, 1200, 64);
        assert!(!units.is_empty(), "the part travels");
        SessionPacket {
            ack: 0,
            clock: None,
            owners: Vec::new(),
            check: None,
            events: Vec::new(),
            units,
        }
        .encode()
        .unwrap()
    };
    side.client.receive(&welcome.encode().unwrap()).unwrap();
    assert_eq!(side.client.state(), ClientState::Seated);
    // Five parts, one every sixty ticks: three hundred ticks, three limits, and no end.
    for i in 0..5u64 {
        for now in (i * 60 + 1)..=(i * 60 + 60) {
            side.step(now);
            assert_eq!(side.client.state(), ClientState::Seated, "at {now}");
        }
        let frame = part(&mut outbox, vec![(EntityId(900 + i), None)]);
        side.client.receive(&frame).unwrap();
    }
    let state = side.client.state_json();
    assert_eq!(state["document"]["records_applied"], json!(5), "{state}");
    // Then silence: the wait starts afresh at the step after the last part (300), and ends
    // a hundred ticks later.
    for now in 301..=400 {
        side.step(now);
        assert_eq!(side.client.state(), ClientState::Seated, "at {now}");
    }
    side.step(401);
    assert_eq!(side.client.state(), ClientState::TimedOut);
    assert!(side.client.timeout().unwrap().contains("no state"));
}

#[test]
fn a_server_that_sends_its_document_slowly_for_longer_than_the_limit_is_joined() {
    let (full, ids) = world(300);
    // The client opened the game as it was before the boxes were added: the same game, by
    // its fingerprint; the join brings it the three hundred records.
    let (opened, _) = world(0);
    let config = session_config();
    let mut host = Host::over(full, config, Some(opened.clone()));
    let mut side = Side::new(
        1,
        NetClient::new(hello("ana", 0), opened).unwrap(),
        clean(),
        1,
    );
    side.client.set_patience(patience(100, 100)).unwrap();
    host.net.connect(side.conn).unwrap();
    // The host writes every tenth tick only: slow, but living. Each write takes one unit
    // of the document over its budget (a sender always sends one), so the three hundred
    // records, a message of some twenty units, come in some two hundred ticks of writing,
    // two thousand ticks of the world: far over the limit of a hundred, and never a hundred
    // ticks without a part coming.
    let mut seated_at = None;
    let mut clock_at = None;
    let mut document_at = None;
    for now in 1..=20_000u64 {
        host.tick(&mut [&mut side], now, true, now % 10 == 1);
        side.step(now);
        assert_ne!(
            side.client.state(),
            ClientState::TimedOut,
            "at {now}: {:?}",
            side.client.timeout()
        );
        if seated_at.is_none() && side.client.state() == ClientState::Seated {
            seated_at = Some(now);
        }
        if clock_at.is_none() && side.client.clock().is_some() {
            clock_at = Some(now);
        }
        if document_at.is_none() && host.document_equal(&side.client) {
            document_at = Some(now);
            break;
        }
    }
    let seated_at = seated_at.expect("seated");
    let clock_at = clock_at.expect("a state came");
    let document_at = document_at.unwrap_or_else(|| {
        panic!(
            "the document did not come whole: {}",
            side.client.state_json()["document"]
        )
    });
    assert!(
        clock_at <= seated_at + 30,
        "the first state is early: {clock_at}"
    );
    assert!(
        document_at > seated_at + 100,
        "the document took longer than the limit: {document_at} after {seated_at}"
    );
    assert_eq!(side.client.state(), ClientState::Seated);
    assert!(side.client.timeout().is_none());
    assert_eq!(
        host.joined
            .iter()
            .map(|(seat, _)| *seat)
            .collect::<Vec<_>>(),
        vec![1]
    );
    assert_eq!(
        side.client.welcome().map(|w| w.owned.clone()),
        Some(vec![ids[0]])
    );
}

#[test]
fn over_a_link_that_loses_three_frames_in_ten_clients_are_seated_within_their_patience() {
    let (world, ids) = world(0);
    let mut host = Host::new(world.clone(), session_config());
    let lossy = Profile {
        latency_ticks: u32::try_from(LATENCY).unwrap(),
        jitter_ticks: 2,
        loss_per_mille: 300,
        duplicate_per_mille: 50,
    };
    let mut ana = Side::new(
        1,
        NetClient::new(hello("ana", 0), world.clone()).unwrap(),
        lossy,
        1,
    );
    let mut ben = Side::new(
        2,
        NetClient::new(hello("ben", 0), world.clone()).unwrap(),
        lossy,
        2,
    );
    host.net.connect(ana.conn).unwrap();
    host.net.connect(ben.conn).unwrap();
    assert_eq!(
        (
            ana.client.state_json()["patience"]["hello_ticks"].clone(),
            ben.client.state_json()["patience"]["first_state_ticks"].clone()
        ),
        (json!(600), json!(1800)),
        "the defaults: ten and thirty seconds"
    );
    // Ben's host steps him from tick 200.
    const BEN_AT: u64 = 200;
    let mut seated = [None; 2];
    let mut timed_out_at = None;
    let mut note = |side: &Side, index: usize, now: u64| {
        if side.client.state() == ClientState::TimedOut {
            timed_out_at = Some((index, now));
        }
        if seated[index].is_none() && side.client.state() == ClientState::Seated {
            seated[index] = Some(now);
        }
    };
    for now in 1..=1_200u64 {
        host.tick(&mut [&mut ana, &mut ben], now, true, true);
        ana.step(now);
        note(&ana, 0, now);
        if now >= BEN_AT {
            ben.step(now);
            note(&ben, 1, now);
        }
    }
    assert_eq!(timed_out_at, None, "nobody gave up");
    for (at, who, from) in [(seated[0], "ana", 1), (seated[1], "ben", BEN_AT)] {
        let at = at.unwrap_or_else(|| panic!("{who} is seated"));
        assert!(at <= from + 600, "{who} was seated at {at}");
    }
    for side in [&ana, &ben] {
        assert_eq!(side.client.state(), ClientState::Seated);
        assert!(side.client.clock().is_some());
        assert!(side.client.timeout().is_none());
        assert!(host.document_equal(&side.client));
    }
    // The hellos were repeated until one came through: the links lost about three in ten.
    let lost = ana.up.stats().lost + ben.up.stats().lost;
    let sent = ana.up.stats().sent + ben.up.stats().sent;
    assert!(
        lost * 10 >= sent * 2 && lost * 10 <= sent * 4,
        "{lost} of {sent}"
    );
    let owned: Vec<Vec<EntityId>> = host.joined.iter().map(|(_, owned)| owned.clone()).collect();
    assert!(owned.contains(&vec![ids[0]]) && owned.contains(&vec![ids[1]]));
}

#[test]
fn a_patience_outside_its_range_is_an_error_naming_its_field() {
    let (world, _) = world(0);
    let mut client = NetClient::new(hello("ana", 0), world).unwrap();
    for (wrong, field) in [
        (patience(0, 100), "hello_ticks"),
        (patience(100, 2_160_001), "first_state_ticks"),
    ] {
        match client.set_patience(wrong) {
            Err(NetError::Config {
                field: said,
                detail,
            }) => {
                assert_eq!(said, field);
                assert!(detail.contains("1 to 2160000"), "{detail}");
            }
            other => panic!("not the error: {other:?}"),
        }
        // Refused, the patience it had stands.
        assert_eq!(
            client.state_json()["patience"],
            json!({"hello_ticks": 600, "first_state_ticks": 1800})
        );
    }
    // The edges of the range are taken.
    client.set_patience(patience(1, 2_160_000)).unwrap();
    assert_eq!(
        client.state_json()["patience"],
        json!({"hello_ticks": 1, "first_state_ticks": 2160000})
    );
}

/// An echo is not progress. A seated client asks for echoes and a living server answers
/// them; a server that seats, answers echoes and never sends a state kept the client waiting
/// for ever, for every packet read started the wait afresh (found in review, 2026-12-27).
/// Only the document (units taken) or a state arriving counts.
#[test]
fn a_host_that_answers_echoes_only_ends_at_the_limit() {
    let (world, _) = world(0);
    let mut side = Side::new(
        1,
        NetClient::new(hello("ana", 0), world).unwrap(),
        clean(),
        1,
    );
    side.client.set_patience(patience(600, 100)).unwrap();
    let welcome = Welcome {
        seat: 1,
        token: 7,
        tick: 4,
        send_every_ticks: 3,
        role: Role::Player,
        owned: vec![EntityId(1)],
    };
    side.client.receive(&welcome.encode().unwrap()).unwrap();
    assert_eq!(side.client.state(), ClientState::Seated);
    // The server answers every echo the client sends, and sends nothing else: no state, no
    // document. An echo every ten ticks is far within the limit of a hundred.
    let mut echoed = 0;
    let mut gave_up = None;
    for now in 0..=400u64 {
        side.step(now);
        if side.client.state() == ClientState::TimedOut {
            gave_up = Some(now);
            break;
        }
        if now % 10 == 0 {
            side.client
                .receive(&gamecraft_net::echo::encode(now, Some(now)))
                .unwrap();
            echoed += 1;
        }
    }
    assert!(
        echoed >= 10,
        "the server was heard from within the limit, {echoed} times"
    );
    assert_eq!(
        gave_up,
        Some(100),
        "it gives up a hundred ticks after the welcome: echoes are not progress"
    );
    let why = side.client.timeout().unwrap().to_string();
    assert!(why.contains("no state"), "{why}");
    // A session packet that carries no unit and no clock is not progress either.
    let mut side = Side::new(
        1,
        NetClient::new(hello("ben", 0), World::new("unused", 1)).unwrap(),
        clean(),
        2,
    );
    side.client.set_patience(patience(600, 100)).unwrap();
    side.client.receive(&welcome.encode().unwrap()).unwrap();
    let empty = SessionPacket {
        ack: 0,
        clock: None,
        owners: Vec::new(),
        check: None,
        events: Vec::new(),
        units: Vec::new(),
    }
    .encode()
    .unwrap();
    let mut gave_up = None;
    for now in 0..=400u64 {
        side.step(now);
        if side.client.state() == ClientState::TimedOut {
            gave_up = Some(now);
            break;
        }
        if now % 10 == 0 {
            side.client.receive(&empty).unwrap();
        }
    }
    assert_eq!(
        gave_up,
        Some(100),
        "an empty session packet is not progress"
    );
}

/// A refusal that comes after the client stopped waiting is still the server's answer, and a
/// better one than "nobody answered": the server is there and says why it will not have this
/// seat. Until 2026-12-27 a client that timed out ignored everything, and under a heavy load
/// (the server slow to answer) a seat that opened another world ended with "stopped waiting"
/// instead of the refusal and its reason (the command line's `net_mcp` test, review 1).
#[test]
fn a_refusal_after_the_wait_ended_still_refuses_with_its_reason() {
    let (world, _) = world(0);
    let mut side = Side::new(
        1,
        NetClient::new(hello("ana", 0), world).unwrap(),
        clean(),
        1,
    );
    side.client.set_patience(patience(50, 100)).unwrap();
    for now in 0..=60u64 {
        side.step(now);
    }
    assert_eq!(
        side.client.state(),
        ClientState::TimedOut,
        "nobody answered"
    );
    // The server's answer comes late: it refuses the fingerprint.
    let refusal = Refusal {
        reason: "the server's project has the fingerprint 0000000000000001 and this client's \
                 is 0000000000000002: open the server's world"
            .to_string(),
    };
    side.client.receive(&refusal.encode()).unwrap();
    assert_eq!(side.client.state(), ClientState::Refused);
    assert_eq!(side.client.refusal(), Some(refusal.reason.as_str()));
    // And it sends nothing more, as a refused client does not.
    let frames = side.client.send(1000, None).unwrap_or_default();
    assert!(frames.is_empty(), "{frames:?}");
}
