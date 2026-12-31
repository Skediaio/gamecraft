//! The session over the loopback, end to end (`docs/design/networking.md`, step 2): a real
//! session of the engine on the server's side, two players and a game master as clients,
//! every link with latency, jitter, loss and duplicates.
//!
//! Its oracles: a game master's `entity.add` and `environment.set` reach both players in
//! journal order; each client's document equals the server's for what it holds (every entity
//! that does not move, and the records of the moving entities relevant to it); every input a
//! client sent acts in its tick on the server, exactly as sent, though input packets were
//! lost; and `net.state` says it all.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use std::collections::{BTreeMap, BTreeSet};

use gamecraft_engine::Recipient;
use gamecraft_engine::Session;
use gamecraft_math::Rng;
use gamecraft_net::packet::packet_type;
use gamecraft_net::session::{moving, record};
use gamecraft_net::{
    AbsentRule, ClientId, ClientState, Event, Exact, Hello, INTERP_TICKS, Link, Loopback,
    NetClient, NetServer, Pose, Predictor, Profile, Replica, Role, SeatState, ServerConfig,
    SessionConfig, capture, exact_states, total_journal,
};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Health, Launcher, Tags, Terrain, TerrainSource,
    World,
};
use serde_json::{Map, Value, json};

const FINGERPRINT: u64 = 0x005e_ed0f_9a3e;
const ENGINE: &str = "test-engine";
/// How far ahead of the server's tick a player stamps its input: the latency and the jitter,
/// and room for a few packets lost in a row.
const LEAD: u64 = 10;

/// A flat world of 256 metres: two characters ten metres apart, one far away, and a crate.
fn world() -> (World, [EntityId; 3], EntityId) {
    let mut world = World::new("net", 7);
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
        add("far", [200.0, 0.0, 200.0], character()),
    ];
    let crate_id = add("crate", [64.0, 0.0, 70.0], Vec::new());
    (world, ids, crate_id)
}

fn hello(name: &str, role: Role) -> Hello {
    Hello {
        fingerprint: FINGERPRINT,
        engine: ENGINE.to_string(),
        target: "native".to_string(),
        name: name.to_string(),
        role,
        token: 0,
    }
}

fn session_config() -> SessionConfig {
    SessionConfig {
        fingerprint: FINGERPRINT,
        engine: ENGINE.to_string(),
        open_game_master: true,
        ..SessionConfig::default()
    }
}

fn replication_config() -> ServerConfig {
    ServerConfig {
        enter_m: 50.0,
        leave_m: 60.0,
        ..ServerConfig::default()
    }
}

/// A client with its two links.
struct Peer {
    conn: ClientId,
    client: NetClient,
    down: Loopback,
    up: Loopback,
    /// The inputs it sent, by the tick they are for.
    sent: BTreeMap<u64, Map<String, Value>>,
    /// Its requests' replies.
    replies: Vec<(u64, Result<Value, String>)>,
    /// How far ahead of the server's tick it stamps its input.
    lead: u64,
    /// Whether it predicts its own character, and its predictor once it runs.
    predict: bool,
    predictor: Option<Predictor>,
    /// The world version its predictor took, and the newest exact state of its own character.
    version: u64,
    last_exact: Option<(u64, Exact)>,
    /// After every tick: the local tick, the tick predicted and the own state predicted.
    predicted: Vec<(u64, u64, Exact)>,
    /// Each correction: the local tick it was made at and the server's tick it was of.
    corrections: Vec<(u64, u64)>,
}

/// The server's host: the engine's session and the network session.
struct Host {
    session: Session,
    net: NetServer,
    /// The inputs applied, by seat and tick, as the client wrote them.
    applied: BTreeMap<(u32, u64), Map<String, Value>>,
    joined: BTreeMap<u32, (Role, Vec<EntityId>)>,
    absent: Vec<u32>,
    gone: Vec<u32>,
    /// What lag compensation did to each shot: seat, shooter, outcome, the character met.
    compensated: Vec<(u32, EntityId, &'static str, Option<EntityId>)>,
    /// The server's replicas of every tick.
    history: BTreeMap<u64, BTreeMap<EntityId, Replica>>,
    /// The server's exact states of the characters seats play, of every tick.
    exact: BTreeMap<u64, BTreeMap<EntityId, Exact>>,
    /// What each client showed after each tick: its index, the tick, its render tick, and
    /// the pose of every moving entity it holds at that render tick.
    shown: Vec<(usize, u64, u64, BTreeMap<EntityId, Pose>)>,
}

fn journal_len(session: &Session) -> u64 {
    session
        .journal()
        .map_or(0, |journal| journal.entries.len() as u64)
}

impl Host {
    fn new(world: World) -> Host {
        let mut session = Session::new(world);
        session.run("sim.start", &json!({})).unwrap();
        // The document both sides opened; the running world's differences from it are the
        // first edit.
        let net =
            NetServer::new(session_config(), replication_config(), session.document()).unwrap();
        // The world before the first step is the server's tick 0: a client whose render tick
        // is still before its first state shows that state, which is where tick 0 had it.
        let history = BTreeMap::from([(0, capture(session.live().unwrap()))]);
        Host {
            session,
            net,
            applied: BTreeMap::new(),
            joined: BTreeMap::new(),
            absent: Vec::new(),
            gone: Vec::new(),
            compensated: Vec::new(),
            history,
            exact: BTreeMap::new(),
            shown: Vec::new(),
        }
    }

    fn tick(&self) -> u64 {
        self.session.live().map(|sim| sim.tick()).unwrap()
    }

    /// Runs what the clients asked: their commands (in seat order, each checked against its
    /// right), then the inputs of tick `now`.
    fn handle(&mut self, now: u64) {
        for event in self.net.run_requests(now, &mut self.session) {
            match event {
                Event::Joined { seat, role, owned } => {
                    self.joined.insert(seat, (role, owned));
                }
                Event::Absent { seat, .. } => self.absent.push(seat),
                Event::Gone { seat, .. } => self.gone.push(seat),
                Event::Request { .. } => unreachable!("run_requests runs the requests"),
            }
        }
        for (seat, entity, input) in self.net.take_inputs(now) {
            let mut params = input.clone();
            params.insert("entity".to_string(), json!(entity.0));
            self.session
                .run("sim.input", &Value::Object(params))
                .unwrap();
            assert!(self.applied.insert((seat, now), input).is_none());
        }
    }
}

/// Runs the server and `peers` for the ticks `ticks`; `act` gives each peer's input and
/// requests per tick.
fn run(
    host: &mut Host,
    peers: &mut [Peer],
    ticks: std::ops::RangeInclusive<u64>,
    mut act: impl FnMut(usize, u64, &mut NetClient) -> Option<Map<String, Value>>,
) {
    for now in ticks {
        for peer in peers.iter_mut() {
            while let Some(frame) = peer.up.receive(now) {
                host.net
                    .receive(now, peer.conn, &frame, host.session.current_world())
                    .unwrap();
            }
        }
        host.handle(now);
        host.session.run("sim.step", &json!({"ticks": 1})).unwrap();
        assert_eq!(host.tick(), now);
        // The shots of the tick: lag compensation, then their events.
        host.compensated
            .extend(host.net.compensate(now, &mut host.session));
        host.net.note_shots(now, &host.session);
        host.net.note_bursts(now, &host.session);
        // The messages shown by the step (a trigger's, a script's), as the server's host does.
        host.net.note_messages(now, &host.session);
        let replicas = capture(host.session.live().unwrap());
        host.history.insert(now, replicas.clone());
        host.net.note_owners(now, host.session.live().unwrap());
        let owned: Vec<EntityId> = host.joined.values().flat_map(|(_, o)| o.clone()).collect();
        host.exact
            .insert(now, exact_states(host.session.live().unwrap(), &owned));
        let frames = host.net.send(now, host.session.current_world(), &replicas);
        for (conn, frame) in frames {
            // A peer left out of `peers` has dropped: what is sent to it is lost.
            let Some(peer) = peers.iter_mut().find(|peer| peer.conn == conn) else {
                continue;
            };
            peer.down.send(now, frame).unwrap();
        }
        for (index, peer) in peers.iter_mut().enumerate() {
            while let Some(frame) = peer.down.receive(now) {
                peer.client.receive(&frame).unwrap();
            }
            peer.replies.extend(peer.client.take_replies());
            let render = peer.client.render_tick();
            let timeline = peer.client.timeline();
            let poses = timeline
                .entities()
                .filter_map(|id| Some((id, timeline.pose(id, render)?)))
                .collect();
            host.shown.push((index, now, render, poses));
            let input = act(index, now, &mut peer.client);
            let lead = peer.lead;
            let stamped = input.as_ref().map(|input| (now + lead, input));
            if let Some((tick, input)) = &stamped {
                peer.sent.insert(*tick, (*input).clone());
            }
            predict(peer, now, now + lead, input.as_ref());
            for frame in peer.client.send(now, stamped).unwrap() {
                peer.up.send(now, frame).unwrap();
            }
        }
    }
}

fn peer(conn: u32, client: NetClient, profile: Profile, seed: u64) -> Peer {
    Peer {
        conn: ClientId(conn),
        client,
        down: Loopback::new(profile, seed),
        up: Loopback::new(profile, seed + 100),
        sent: BTreeMap::new(),
        replies: Vec::new(),
        lead: LEAD,
        predict: false,
        predictor: None,
        version: 0,
        last_exact: None,
        predicted: Vec::new(),
        corrections: Vec::new(),
    }
}

/// A client's prediction, after it received the tick's packets and stamped its input for
/// `tick`: reconcile with the owner states that arrived, start or restart the predictor, and
/// predict the tick.
fn predict(peer: &mut Peer, now: u64, tick: u64, input: Option<&Map<String, Value>>) {
    if !peer.predict || peer.client.state() != ClientState::Seated {
        return;
    }
    let Some(&own) = peer.client.welcome().and_then(|w| w.owned.first()) else {
        return;
    };
    for (id, at, exact) in peer.client.take_owner_states() {
        if id != own {
            continue;
        }
        peer.last_exact = Some((at, exact));
        if let Some(p) = peer.predictor.as_mut()
            && p.reconcile(at, &exact).unwrap() > 0
        {
            peer.corrections.push((now, at));
        }
    }
    let render = peer.client.render_tick();
    let timeline = peer.client.timeline();
    let proxies: Vec<(EntityId, Pose)> = timeline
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
        .unwrap();
        for t in at + 1..tick {
            p.predict(t, peer.sent.get(&t), proxies.clone()).unwrap();
        }
        peer.predictor = Some(p);
        peer.version = version;
    } else if version != peer.version {
        if let (Some(p), Some((at, exact))) = (peer.predictor.as_mut(), peer.last_exact) {
            p.restart(peer.client.shown_world(), at, &exact).unwrap();
        }
        peer.version = version;
    }
    if let Some(p) = peer.predictor.as_mut() {
        if tick > p.tick() {
            p.predict(tick, input, proxies).unwrap();
        }
        peer.predicted.push((now, p.tick(), p.state().unwrap()));
    }
}

fn lossy() -> Profile {
    Profile {
        latency_ticks: 3,
        jitter_ticks: 2,
        loss_per_mille: 100,
        duplicate_per_mille: 50,
    }
}

/// The input of a player in a tick: walk, turning a little every tick, so that an input
/// applied in another tick would show.
fn walk(index: usize, now: u64) -> Map<String, Value> {
    let mut input = Map::new();
    input.insert("forward".to_string(), json!(1.0));
    input.insert(
        "yaw_deg".to_string(),
        json!((now % 360) as f64 * 0.25 + index as f64 * 90.0),
    );
    input
}

#[test]
fn a_game_master_and_two_players_share_one_world_over_lossy_links() {
    let (world, ids, crate_id) = world();
    let mut host = Host::new(world.clone());
    let mut peers = Vec::new();
    for (conn, (name, role)) in [
        ("ana", Role::Player),
        ("ben", Role::Player),
        ("gm", Role::GameMaster),
    ]
    .into_iter()
    .enumerate()
    {
        let conn = conn as u32 + 1;
        host.net.connect(ClientId(conn)).unwrap();
        let client = NetClient::new(hello(name, role), world.clone()).unwrap();
        peers.push(peer(conn, client, lossy(), u64::from(conn) * 7));
    }
    // Play: the players walk; the game master adds a barrel, turns the evening on and adds a
    // lamp post, in that order.
    run(&mut host, &mut peers, 1..=420, |index, now, client| {
        if client.state() != ClientState::Seated {
            return None;
        }
        if index == 2 {
            let request = match now {
                60 => Some((
                    "entity.add",
                    json!({"name": "barrel", "position": [62, 0, 66]}),
                )),
                90 => Some(("environment.set", json!({"time_of_day_h": 18.5}))),
                120 => Some((
                    "entity.add",
                    json!({"name": "lamp", "position": [66, 0, 58],
                           "components": [{"type": "shape", "kind": "box", "size": [0.2, 4, 0.2]}]}),
                )),
                _ => None,
            };
            if let Some((method, params)) = request {
                client.request(method, params).unwrap();
            }
            return None;
        }
        Some(walk(index, now))
    });
    // A quiet stretch in which nobody asks anything new: what is on its way arrives.
    run(&mut host, &mut peers, 421..=540, |index, now, client| {
        (index < 2 && client.state() == ClientState::Seated).then(|| walk(index, now))
    });

    // Everyone is seated: the players with the two near characters, the master with none.
    let owned: BTreeSet<EntityId> = host
        .joined
        .values()
        .flat_map(|(_, owned)| owned.iter().copied())
        .collect();
    assert_eq!(owned, BTreeSet::from([ids[0], ids[1]]));
    assert_eq!(host.joined.len(), 3);
    assert!(host.absent.is_empty());
    for peer in &peers {
        assert_eq!(peer.client.state(), ClientState::Seated);
    }

    // The master's three commands succeeded and reached both players, in journal order.
    let gm = &peers[2];
    assert_eq!(gm.replies.len(), 3, "{:?}", gm.replies);
    assert!(gm.replies.iter().all(|(_, result)| result.is_ok()));
    for peer in &peers {
        let commands: Vec<(u64, String)> = peer
            .client
            .edits()
            .filter_map(|(journal, command)| command.clone().map(|c| (*journal, c)))
            .collect();
        let names: Vec<&str> = commands.iter().map(|(_, c)| c.as_str()).collect();
        assert_eq!(names, ["entity.add", "environment.set", "entity.add"]);
        assert!(commands.windows(2).all(|pair| pair[0].0 < pair[1].0));
        let journals: Vec<u64> = peer.client.edits().map(|(journal, _)| *journal).collect();
        assert!(journals.windows(2).all(|pair| pair[0] <= pair[1]));
    }

    // Each client's document equals the server's for what it holds.
    let server_world = host.session.current_world();
    let movers = moving(server_world);
    for (index, peer) in peers.iter().enumerate() {
        let held = peer.client.world();
        assert_eq!(held.environment, server_world.environment, "peer {index}");
        assert_eq!(held.environment.time_of_day_h, 18.5);
        for entity in server_world.entities() {
            if movers.contains(&entity.id) {
                continue;
            }
            assert_eq!(held.entity(entity.id), Some(entity), "peer {index}");
        }
        assert!(held.find("barrel").is_ok() && held.find("lamp").is_ok());
        assert_eq!(held.entity(crate_id), server_world.entity(crate_id));
        let relevant = host.net.replication().relevant(peer.conn).unwrap();
        for entity in held.entities() {
            if movers.contains(&entity.id) {
                assert!(relevant.contains(&entity.id), "peer {index}: {}", entity.id);
                let exact = server_world.entity(entity.id).map(record);
                assert_eq!(Some(entity), exact.as_ref(), "peer {index}");
            } else {
                assert!(server_world.entity(entity.id).is_some());
            }
        }
        // The far character was dropped at the join and never came.
        assert!(held.entity(ids[2]).is_none(), "peer {index}");
        assert_eq!(peer.client.stats().records_failed, 0);
    }
    // The players hold each other; the master, who looks at nothing yet, holds no mover.
    for peer in &peers[..2] {
        let held = peer.client.world();
        assert!(held.entity(ids[0]).is_some() && held.entity(ids[1]).is_some());
    }
    assert!(
        peers[2]
            .client
            .world()
            .entities()
            .all(|e| !movers.contains(&e.id))
    );

    // Every input acted in its tick, exactly as sent, though input packets were lost on the
    // way: each was repeated until acknowledged.
    let seats: BTreeMap<ClientId, u32> = host
        .net
        .seats()
        .into_iter()
        .filter_map(|(seat, _, _, owned)| {
            let conn = peers.iter().find(|peer| {
                peer.client
                    .welcome()
                    .is_some_and(|welcome| welcome.seat == seat && welcome.owned == owned)
            })?;
            Some((conn.conn, seat))
        })
        .collect();
    let last = host.tick();
    for peer in &peers[..2] {
        let seat = seats[&peer.conn];
        let mut checked = 0;
        for (tick, input) in &peer.sent {
            if *tick > last {
                continue;
            }
            assert_eq!(host.applied.get(&(seat, *tick)), Some(input), "tick {tick}");
            checked += 1;
        }
        assert!(checked > 400, "{checked}");
        assert!(peer.up.stats().lost > 20, "{:?}", peer.up.stats());
        let stats = host.net.seat_stats(seat).unwrap();
        assert_eq!(stats.inputs_missing, 0, "{stats:?}");
        // A walking character's record is sent when it enters, not every tick.
        assert!(stats.records_sent <= 8, "{stats:?}");
    }

    // net.state says it all.
    let state = host.net.state_json(last);
    assert_eq!(state["role"], "server");
    assert_eq!(state["seats"].as_array().unwrap().len(), 3);
    for seat in state["seats"].as_array().unwrap() {
        assert_eq!(seat["state"], "connected");
        assert!(seat["document"]["edits"].as_u64().unwrap() >= 4, "{seat}");
        assert!(seat["replication"]["packets_sent"].as_u64().unwrap() > 100);
    }
    let roles: BTreeSet<&str> = state["seats"]
        .as_array()
        .unwrap()
        .iter()
        .map(|seat| seat["role"].as_str().unwrap())
        .collect();
    assert_eq!(roles, BTreeSet::from(["player", "game_master"]));
    let player = state["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["role"] == "player")
        .unwrap();
    assert!(player["inputs"]["applied"].as_u64().unwrap() > 400);
    assert_eq!(player["inputs"]["missing"], 0);
    let client_state = peers[0].client.state_json();
    assert_eq!(client_state["state"], "seated");
    assert_eq!(client_state["seat_role"], "player");
    assert!(client_state["document"]["edits"].as_u64().unwrap() >= 4);
}

#[test]
fn another_game_or_engine_is_refused_with_a_sentence() {
    let (world, _, _) = world();
    let mut host = Host::new(world.clone());
    let mut other_game = hello("x", Role::Player);
    other_game.fingerprint = 1;
    let mut other_engine = hello("y", Role::Player);
    other_engine.engine = "0.0.1".to_string();
    let mut peers = Vec::new();
    for (conn, hello) in [other_game, other_engine].into_iter().enumerate() {
        let conn = conn as u32 + 1;
        host.net.connect(ClientId(conn)).unwrap();
        peers.push(peer(
            conn,
            NetClient::new(hello, world.clone()).unwrap(),
            Profile::default(),
            conn as u64,
        ));
    }
    run(&mut host, &mut peers, 1..=20, |_, _, _| None);
    assert_eq!(peers[0].client.state(), ClientState::Refused);
    assert!(
        peers[0]
            .client
            .refusal()
            .unwrap()
            .contains("open the same game")
    );
    assert_eq!(peers[1].client.state(), ClientState::Refused);
    assert!(peers[1].client.refusal().unwrap().contains("0.0.1"));
    assert!(host.joined.is_empty());
    assert_eq!(host.net.stats().refused, 2);
}

#[test]
fn a_client_that_falls_silent_goes_absent_and_leaves_nothing_behind() {
    let (world, ids, _) = world();
    let mut host = Host::new(world.clone());
    let mut config = session_config();
    config.timeout_ticks = 60;
    host.net = NetServer::new(config, replication_config(), host.session.document()).unwrap();
    host.net.connect(ClientId(1)).unwrap();
    let mut peers = vec![peer(
        1,
        NetClient::new(hello("ana", Role::Player), world.clone()).unwrap(),
        Profile::default(),
        1,
    )];
    run(&mut host, &mut peers, 1..=30, |_, now, client| {
        (client.state() == ClientState::Seated).then(|| walk(0, now))
    });
    assert_eq!(host.joined.len(), 1);
    assert!(host.net.replication().clients().any(|c| c == ClientId(1)));
    // From now on the client sends nothing at all, and acknowledges nothing: entities that
    // leave its relevant set would pile up for it without the timeout.
    for now in 31..=200 {
        host.handle(now);
        host.session.run("sim.step", &json!({"ticks": 1})).unwrap();
        let replicas = capture(host.session.live().unwrap());
        host.net.send(now, host.session.current_world(), &replicas);
    }
    host.handle(201);
    assert_eq!(host.absent, vec![1]);
    let seats = host.net.seats();
    assert_eq!(seats.len(), 1);
    assert_eq!(seats[0].2, SeatState::Absent);
    assert_eq!(seats[0].3, vec![ids[0]]);
    // The replication forgot the client whole.
    assert_eq!(host.net.replication().clients().count(), 0);
    // Its inputs ran out ten ticks after it fell silent: the ticks until it went absent
    // found none (and none before its first input counts).
    let missing = host.net.seat_stats(1).unwrap().inputs_missing;
    assert!((40..=60).contains(&missing), "{missing}");
    // Its connection is gone: a packet of it is an error, and changes nothing.
    assert!(
        host.net
            .receive(202, ClientId(1), &[1, 2], host.session.current_world())
            .is_err()
    );
}

#[test]
fn hostile_packets_are_errors_never_panics_and_do_not_disturb_another_seat() {
    let (world, _, _) = world();
    let mut host = Host::new(world.clone());
    let mut peers = Vec::new();
    for (conn, (name, role)) in [("ana", Role::Player), ("eve", Role::Spectator)]
        .into_iter()
        .enumerate()
    {
        let conn = conn as u32 + 1;
        host.net.connect(ClientId(conn)).unwrap();
        let client = NetClient::new(hello(name, role), world.clone()).unwrap();
        peers.push(peer(conn, client, Profile::default(), u64::from(conn)));
    }
    host.net.connect(ClientId(9)).unwrap();
    let act = |index: usize, now: u64, client: &mut NetClient| {
        (index == 0 && client.state() == ClientState::Seated).then(|| walk(0, now))
    };
    run(&mut host, &mut peers, 1..=30, act);
    let mut rng = Rng::new(17);
    let mut client = NetClient::new(hello("bob", Role::Spectator), world.clone()).unwrap();
    for round in 0..30_000u32 {
        let len = rng.below(80) as usize;
        let mut bytes: Vec<u8> = (0..len).map(|_| rng.below(256) as u8).collect();
        if round % 2 == 0 && bytes.len() >= 2 {
            bytes[0] = gamecraft_net::PROTOCOL_VERSION;
            bytes[1] = 1 + (round % 6) as u8;
        }
        // From a connection without a seat, from the spectator's, and to a client.
        let world = host.session.current_world();
        let _ = host.net.receive(31, ClientId(9), &bytes, world);
        let _ = host.net.receive(31, ClientId(2), &bytes, world);
        let _ = client.receive(&bytes);
    }
    // The player plays on, undisturbed.
    run(&mut host, &mut peers, 31..=90, act);
    assert!(host.absent.is_empty());
    let seats = host.net.seats();
    assert_eq!(seats.len(), 2, "noise took no seat");
    let player = seats.iter().find(|seat| seat.1 == Role::Player).unwrap().0;
    let spectator = seats
        .iter()
        .find(|seat| seat.1 == Role::Spectator)
        .unwrap()
        .0;
    assert!(host.net.seat_stats(spectator).unwrap().bad_packets > 1000);
    let stats = host.net.seat_stats(player).unwrap();
    assert_eq!(stats.bad_packets, 0);
    assert_eq!(stats.inputs_missing, 0);
    assert!(stats.inputs_applied > 50, "{stats:?}");
    assert!(host.net.stats().bad_packets > 1000);
}

/// The distance between a shown pose and a replica, metres.
fn off_m(pose: &Pose, replica: &Replica) -> f64 {
    let p = replica.position();
    (0..3)
        .map(|k| (pose.position[k] - p[k]).powi(2))
        .sum::<f64>()
        .sqrt()
}

/// Step 3's oracle: what a client shows of another player is where the server had it
/// `interp_ticks` before the newest state the client heard of, exactly where a state of that
/// tick arrived and on the line between two states elsewhere, across lost packets; and an
/// engine session over the client's world answers `entity.get` with it.
#[test]
fn a_client_shows_the_other_player_where_the_server_had_it_interp_ticks_ago() {
    let (world, ids, _) = world();
    let mut host = Host::new(world.clone());
    let mut peers = Vec::new();
    for (conn, name) in ["ana", "ben"].into_iter().enumerate() {
        let conn = conn as u32 + 1;
        host.net.connect(ClientId(conn)).unwrap();
        let client = NetClient::new(hello(name, Role::Player), world.clone()).unwrap();
        peers.push(peer(conn, client, lossy(), u64::from(conn) * 11));
    }
    run(&mut host, &mut peers, 1..=360, |index, now, client| {
        (client.state() == ClientState::Seated).then(|| walk(index, now))
    });
    assert!(peers.iter().all(|peer| peer.down.stats().lost > 5));
    // Each player's own character and the other's.
    let own = |index: usize| host.joined.get(&(index as u32 + 1)).unwrap().1[0];
    assert_eq!([own(0), own(1)], [ids[0], ids[1]]);

    let (mut exact, mut between, mut worst) = (0, 0, 0.0_f64);
    for (index, now, render, poses) in &host.shown {
        let other = own(1 - index);
        let Some(pose) = poses.get(&other) else {
            continue;
        };
        // Once the client hears of the server, the render tick follows it at `interp_ticks`
        // and the latency.
        if *now > 60 {
            assert!(
                *render + INTERP_TICKS <= *now && *now <= *render + INTERP_TICKS + 20,
                "client {index} at {now} shows {render}"
            );
        }
        let server = host.history.get(render).unwrap().get(&other).unwrap();
        let off = off_m(pose, server);
        worst = worst.max(off);
        if peers[*index].client.timeline().has_state(other, *render) || *pose == Pose::of(server) {
            exact += 1;
        } else {
            between += 1;
        }
        // A walk at a few metres a second, turning slowly: between two states a few ticks
        // apart the straight line is centimetres from the path.
        assert!(
            off < 0.05,
            "client {index} at {now}: {off} m off at {render}"
        );
    }
    println!("shown: {exact} on a state, {between} between; worst {worst:.4} m");
    // States arrive every third tick and the render tick is six behind the newest, so it
    // falls on a state unless that state's packet was lost.
    assert!(exact > 200 && between > 20, "{exact} {between}");

    // `entity.get` on a client: an engine session over its world at a tick of a state it
    // received answers the server's replica of that tick, to the millimetre.
    let client = &peers[0].client;
    let other = own(1);
    let tick = (0..=client.render_tick())
        .rev()
        .find(|tick| client.timeline().has_state(other, *tick))
        .unwrap();
    let mut session = Session::new(client.world_at(tick));
    let got = session.run("entity.get", &json!({"id": other.0})).unwrap();
    let server = host.history.get(&tick).unwrap().get(&other).unwrap();
    let position: Vec<f64> = serde_json::from_value(got["position"].clone()).unwrap();
    assert_eq!(position, server.position().to_vec(), "{got}");
    let yaw = got["rotation_y_deg"].as_f64().unwrap();
    let want = gamecraft_net::replica::turn_to_deg(server.rotation[0]);
    assert!((yaw - want).abs() < 1e-9, "{yaw} {want}");
    // The proxy is a record of the server's, without a pose of its own: its components are
    // the server's.
    let ours = client.world().entity(other).unwrap();
    assert_eq!(
        ours.components,
        host.session
            .current_world()
            .entity(other)
            .unwrap()
            .components
    );
    // `net.state` of a client says what it shows.
    let state = client.state_json();
    assert_eq!(state["render_tick"], json!(client.render_tick()));
    assert_eq!(state["interp_ticks"], json!(INTERP_TICKS));
}

#[test]
fn a_client_refuses_an_interpolation_delay_past_ten_seconds() {
    let (world, _, _) = world();
    let mut client = NetClient::new(hello("ana", Role::Player), world).unwrap();
    client.set_interp_ticks(0).unwrap();
    client.set_interp_ticks(600).unwrap();
    let error = client.set_interp_ticks(601).unwrap_err().to_string();
    assert!(error.contains("interp_ticks"), "{error}");
}

/// Links of `latency` ticks each way, nothing lost.
fn clean(latency_ticks: u64) -> Profile {
    Profile {
        latency_ticks: u32::try_from(latency_ticks).unwrap(),
        jitter_ticks: 0,
        loss_per_mille: 0,
        duplicate_per_mille: 0,
    }
}

/// Ana (predicting) and Ben, players over links of `latency` ticks each way, stamping their
/// input `latency + 4` ticks ahead.
fn two_players(host: &mut Host, world: &World, latency: u64) -> Vec<Peer> {
    let mut peers = Vec::new();
    for (conn, name) in ["ana", "ben"].into_iter().enumerate() {
        let conn = conn as u32 + 1;
        host.net.connect(ClientId(conn)).unwrap();
        let client = NetClient::new(hello(name, Role::Player), world.clone()).unwrap();
        let mut p = peer(conn, client, clean(latency), u64::from(conn) * 13);
        p.lead = latency + 4;
        p.predict = conn == 1;
        peers.push(p);
    }
    peers
}

/// Step 4's first oracle: at 100 ms each way the own character moves in the very tick its
/// input is for, as the client presses, and the prediction of every tick the server answers
/// equals the server's state to the bit: nothing is ever corrected on open ground.
#[test]
fn a_player_predicts_its_own_walk_to_the_bit_at_a_hundred_milliseconds_each_way() {
    const PRESS: u64 = 150;
    let (world, ids, _) = world();
    let mut host = Host::new(world.clone());
    let mut peers = two_players(&mut host, &world, 6);
    run(&mut host, &mut peers, 1..=450, |index, now, client| {
        if client.state() != ClientState::Seated || (index == 0 && now < PRESS) {
            return None;
        }
        Some(walk(index, now))
    });
    let peer = &peers[0];
    let lead = peer.lead;
    let p = peer.predictor.as_ref().unwrap();
    let stats = *p.stats();
    println!("prediction at 100 ms: {stats:?}");
    assert_eq!(stats.corrected, 0, "{stats:?}");
    assert!(stats.matched > 100, "{stats:?}");
    let mut compared = 0;
    for (tick, states) in &host.exact {
        if let (Some(predicted), Some(server)) = (p.state_at(*tick), states.get(&ids[0])) {
            assert!(
                predicted.same(server),
                "tick {tick}: {predicted:?} {server:?}"
            );
            compared += 1;
        }
    }
    assert!(compared > 50, "{compared}");
    // The press: the prediction made as it is pressed already walks, and is what the server
    // did in that tick, `lead` ticks later.
    let made = |now: u64| *peer.predicted.iter().find(|entry| entry.0 == now).unwrap();
    let (before, pressed) = (made(PRESS - 1), made(PRESS));
    assert_eq!(pressed.1, PRESS + lead);
    assert_ne!(before.2.position, pressed.2.position);
    let server = host.exact[&(PRESS + lead)][&ids[0]];
    assert!(pressed.2.same(&server), "{:?} {server:?}", pressed.2);
    assert_ne!(
        host.exact[&(PRESS + lead - 1)][&ids[0]].position,
        server.position
    );

    // What a copy of the client's world costs, natively (the ring keeps one a tick).
    let world_entities = p.session().live().unwrap().world().entity_count();
    let started = std::time::Instant::now();
    let copies: Vec<_> = (0..100).map(|_| p.session().clone()).collect();
    let each = started.elapsed().as_secs_f64() * 1e6 / copies.len() as f64;
    println!("a copy of the client's session of {world_entities} entities: {each:.1} us");
}

/// A move of the own character the client cannot foresee (the server puts it 2 m aside, as a
/// game master's `entity.set` does) is corrected within a round trip: after it, every
/// prediction equals the server's state of its tick again, to the bit.
#[test]
fn a_move_the_client_cannot_foresee_is_corrected_within_a_round_trip() {
    const MOVED: u64 = 201;
    const ROUND_TRIP: u64 = 12;
    let (world, ids, _) = world();
    let mut host = Host::new(world.clone());
    let mut peers = two_players(&mut host, &world, 6);
    let act = |index: usize, now: u64, client: &mut NetClient| {
        (client.state() == ClientState::Seated && index == 1).then(|| walk(index, now))
    };
    run(&mut host, &mut peers, 1..=MOVED - 1, act);
    let at = host
        .session
        .current_world()
        .entity(ids[0])
        .unwrap()
        .position;
    host.session
        .run(
            "entity.set",
            &json!({"id": ids[0].0, "position": [at[0] + 2.0, at[1], at[2]]}),
        )
        .unwrap();
    run(&mut host, &mut peers, MOVED..=400, act);
    let peer = &peers[0];
    let stats = *peer.predictor.as_ref().unwrap().stats();
    println!(
        "after the move: {stats:?}, corrections {:?}",
        peer.corrections
    );
    assert!(stats.corrected >= 1 && stats.resimulated > 0, "{stats:?}");
    let (made_at, of) = peer.corrections[0];
    assert!(
        of >= MOVED && made_at <= MOVED + ROUND_TRIP,
        "{:?}",
        peer.corrections
    );
    let server = |tick: u64| host.exact[&tick][&ids[0]];
    assert!(server(MOVED).position[0] > at[0] + 1.99);
    for (now, tick, state) in &peer.predicted {
        if *tick > 400 {
            continue;
        }
        // Before the move and a round trip after it, a prediction is the server's state.
        if *tick < MOVED || *now >= MOVED + ROUND_TRIP {
            assert!(state.same(&server(*tick)), "at {now}, tick {tick}");
        }
    }
}

/// The sweep: at 50, 100 and 200 ms each way, a walking player moved by the server every
/// second; how many ticks the client steps again a second, reported.
#[test]
fn the_sweep_of_fifty_a_hundred_and_two_hundred_ms_reports_the_ticks_stepped_again() {
    let mut rates = Vec::new();
    for (ms, latency) in [(50, 3_u64), (100, 6), (200, 12)] {
        let (world, ids, _) = world();
        let mut host = Host::new(world.clone());
        let mut peers = two_players(&mut host, &world, latency);
        let act = |index: usize, now: u64, client: &mut NetClient| {
            (client.state() == ClientState::Seated).then(|| walk(index, now))
        };
        run(&mut host, &mut peers, 1..=120, act);
        let moves = 8;
        for k in 0..moves {
            let at = host
                .session
                .current_world()
                .entity(ids[0])
                .unwrap()
                .position;
            host.session
                .run(
                    "entity.set",
                    &json!({"id": ids[0].0, "position": [at[0] + 0.5, at[1], at[2]]}),
                )
                .unwrap();
            let from = 121 + k * 60;
            run(&mut host, &mut peers, from..=from + 59, act);
        }
        let peer = &peers[0];
        let stats = *peer.predictor.as_ref().unwrap().stats();
        let seconds = (moves * 60) as f64 / 60.0;
        let rate = stats.resimulated as f64 / seconds;
        println!(
            "{ms} ms each way: {} corrections, {} ticks stepped again, {rate:.1} a second; {stats:?}",
            stats.corrected, stats.resimulated
        );
        assert!(
            stats.corrected >= moves && stats.corrected <= 2 * moves,
            "{stats:?}"
        );
        // A correction steps again from the server's tick to the client's: the latency of the
        // state, the lead of the input, a packet's wait.
        let most = peer.lead + latency + 3;
        assert!(stats.resimulated <= stats.corrected * most, "{stats:?}");
        assert_eq!(host.net.seat_stats(1).unwrap().inputs_missing, 0);
        rates.push(rate);
    }
    assert!(rates[0] < rates[1] && rates[1] < rates[2], "{rates:?}");
}

#[test]
fn a_predictor_refuses_a_tick_it_predicted_and_one_too_far_ahead() {
    let (world, ids, _) = world();
    let state = {
        let mut session = Session::new(world.clone());
        session.run("sim.start", &json!({})).unwrap();
        session.run("sim.step", &json!({"ticks": 1})).unwrap();
        exact_states(session.live().unwrap(), &[ids[0]])[&ids[0]]
    };
    let mut p = Predictor::start(world.clone(), ids[0], 10, &state, None).unwrap();
    assert!(p.predict(10, None, Vec::new()).is_err());
    assert!(p.predict(10 + 601, None, Vec::new()).is_err());
    p.predict(11, None, Vec::new()).unwrap();
    // A state of a tick it never predicted is dropped, not an error.
    assert_eq!(p.reconcile(5, &state).unwrap(), 0);
    assert_eq!(p.stats().dropped, 1);
    // A character that is not in the world cannot be predicted.
    assert!(Predictor::start(world, EntityId(999), 10, &state, None).is_err());
    // An engine session that does not play has no character state to write.
    let mut idle = Session::new(World::new("idle", 1));
    let error = idle
        .set_character_state(ids[0], &gamecraft_sim::CharacterState::default())
        .unwrap_err();
    assert!(error.contains("sim.start"), "{error}");
}

/// Whether a reply is the server's refusal by the command's right.
fn refused_by_right(result: &Result<Value, String>) -> bool {
    matches!(result, Err(error) if error.contains("refused for seat"))
}

/// Step 6's oracle: two game masters and a player direct and play one scenario. The masters'
/// commands of one tick run in seat order whatever order they arrived in; the player's world,
/// host and local commands, and its acts for a character it does not play, are refused by
/// sentences that name the command and the seat; its acts for its own character and its
/// queries run. A master's view point makes what is far relevant to it. The host gives a
/// role and sends a seat away.
#[test]
fn two_masters_and_a_player_direct_and_play_one_scenario_with_rights_checked() {
    let (world, ids, _) = world();
    let mut host = Host::new(world.clone());
    let mut peers = Vec::new();
    // Ana plays; Gil asks to be a master (this server lets him); Mia joins as a spectator and
    // is made a master by the host.
    for (conn, (name, role)) in [
        ("ana", Role::Player),
        ("gil", Role::GameMaster),
        ("mia", Role::Spectator),
    ]
    .into_iter()
    .enumerate()
    {
        let conn = conn as u32 + 1;
        host.net.connect(ClientId(conn)).unwrap();
        let client = NetClient::new(hello(name, role), world.clone()).unwrap();
        peers.push(peer(conn, client, clean(3), u64::from(conn)));
    }
    run(&mut host, &mut peers, 1..=20, |_, _, _| None);
    let seat_of = |peers: &[Peer], index: usize| peers[index].client.welcome().unwrap().seat;
    let (ana, gil, mia) = (seat_of(&peers, 0), seat_of(&peers, 1), seat_of(&peers, 2));
    assert!(ana < gil && gil < mia);
    host.net.set_role(mia, Role::GameMaster).unwrap();
    let roles: Vec<Role> = host.net.seats().iter().map(|seat| seat.1).collect();
    assert_eq!(roles, [Role::Player, Role::GameMaster, Role::GameMaster]);
    assert!(
        host.net
            .set_role(99, Role::Player)
            .unwrap_err()
            .to_string()
            .contains("no seat 99")
    );

    // Mia's packets reach the server before Gil's in each tick from now on.
    peers.swap(1, 2);
    let own = ids[0];
    // Where the far character stands on the server (the terrain's edge holds it).
    let far = host
        .session
        .current_world()
        .entity(ids[2])
        .unwrap()
        .position;
    let journal_before = journal_len(&host.session);
    run(&mut host, &mut peers, 21..=80, |index, now, client| {
        if now != 30 {
            return None;
        }
        let requests: Vec<(&str, Value)> = match index {
            // Mia, the second master: her barrel and the evening.
            1 => vec![
                (
                    "entity.add",
                    json!({"name": "mia barrel", "position": [62, 0, 66]}),
                ),
                ("environment.set", json!({"time_of_day_h": 19.0})),
            ],
            // Gil, the first master: his crate, and a view over the far character.
            2 => vec![
                (
                    "entity.add",
                    json!({"name": "gil crate", "position": [66, 0, 58]}),
                ),
                ("net.view", json!({ "points": [far] })),
            ],
            // Ana, the player.
            _ => vec![
                (
                    "entity.add",
                    json!({"name": "ana's own", "position": [60, 0, 62]}),
                ),
                ("sim.stop", json!({})),
                ("hud.set", json!({"text": "mine"})),
                ("sim.release", json!({"entity": ids[1].0})),
                ("sim.release", json!({"entity": own.0})),
                ("entity.get", json!({"id": "second"})),
                ("net.view", json!({"points": [[200.0, 0.0, 200.0]]})),
            ],
        };
        for (method, params) in requests {
            client.request(method, params).unwrap();
        }
        None
    });

    // The masters' commands ran, in seat order: Gil's before Mia's though hers came first.
    let journal = host.session.journal().unwrap();
    let ran: Vec<String> = journal.entries[journal_before as usize..]
        .iter()
        .map(|entry| entry.command.clone())
        .filter(|command| !command.starts_with("sim."))
        .collect();
    assert_eq!(
        ran,
        ["entity.add", "entity.add", "environment.set"],
        "{ran:?}"
    );
    let current = host.session.current_world();
    let gil_crate = current.find("gil crate").unwrap();
    let mia_barrel = current.find("mia barrel").unwrap();
    assert!(gil_crate < mia_barrel, "seat {gil} runs before seat {mia}");
    assert_eq!(current.environment.time_of_day_h, 19.0);
    assert!(current.find("ana's own").is_err());
    for peer in &peers[1..] {
        assert!(
            peer.replies.iter().all(|(_, result)| result.is_ok()),
            "{:?}",
            peer.replies
        );
    }

    // Ana's refusals name the command and her seat; what is hers ran.
    let replies: Vec<&Result<Value, String>> = peers[0].replies.iter().map(|(_, r)| r).collect();
    assert_eq!(replies.len(), 7, "{replies:?}");
    let seat_words = format!("refused for seat {ana}");
    for (index, (command, word)) in [
        ("entity.add", "game_master"),
        ("sim.stop", "host"),
        ("hud.set", "local"),
        ("sim.release", "not a character this seat plays"),
    ]
    .into_iter()
    .enumerate()
    {
        let error = replies[index].as_ref().unwrap_err();
        assert!(
            error.starts_with(command) && error.contains(&seat_words) && error.contains(word),
            "{error}"
        );
    }
    assert!(!refused_by_right(replies[4]), "{:?}", replies[4]);
    assert_eq!(replies[5].as_ref().unwrap()["id"], json!(ids[1].0));
    assert!(
        replies[6]
            .as_ref()
            .unwrap_err()
            .contains("a player sees from its characters")
    );
    let state = host.net.state_json(80);
    let ana_state = state["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|seat| seat["seat"] == ana)
        .unwrap();
    assert_eq!(ana_state["refused_requests"], 4, "{ana_state}");
    // The simulation still runs: the player could not stop it.
    assert!(host.session.live().is_some());

    // Gil's view point over the far character made it relevant to him, and not to Ana.
    let relevant = |peer: &Peer| host.net.replication().relevant(peer.conn).unwrap();
    assert!(
        relevant(&peers[2]).contains(&ids[2]),
        "gil {:?} relevant {:?}, replies {:?}; far at {:?}",
        peers[2].conn,
        relevant(&peers[2]),
        peers[2].replies,
        host.history
            .get(&80)
            .and_then(|h| h.get(&ids[2]))
            .map(|r| r.position())
    );
    assert!(!relevant(&peers[0]).contains(&ids[2]));

    // The host sends Ana away: her client is told, her seat and token are gone, her character
    // stays in the world.
    host.net.kick(ana, "the round is over").unwrap();
    assert!(host.net.seats().iter().all(|seat| seat.0 != ana));
    let frames = host
        .net
        .send(81, host.session.current_world(), &BTreeMap::new());
    for (conn, frame) in frames {
        if conn == peers[0].conn {
            peers[0].client.receive(&frame).unwrap();
        }
    }
    assert_eq!(peers[0].client.state(), ClientState::Refused);
    assert!(
        peers[0]
            .client
            .refusal()
            .unwrap()
            .contains("the round is over")
    );
    assert!(host.session.current_world().entity(own).is_some());
    assert!(host.net.kick(ana, "again").is_err());
}

/// A server that does not open the master's seat refuses a hello that asks for it, saying
/// how to become one.
#[test]
fn a_hello_that_asks_to_be_a_master_is_refused_unless_the_server_opens_it() {
    let (world, _, _) = world();
    let mut host = Host::new(world.clone());
    let config = SessionConfig {
        open_game_master: false,
        ..session_config()
    };
    host.net = NetServer::new(config, replication_config(), host.session.document()).unwrap();
    host.net.connect(ClientId(1)).unwrap();
    let mut peers = vec![peer(
        1,
        NetClient::new(hello("gil", Role::GameMaster), world.clone()).unwrap(),
        Profile::default(),
        1,
    )];
    run(&mut host, &mut peers, 1..=20, |_, _, _| None);
    assert_eq!(peers[0].client.state(), ClientState::Refused);
    assert!(peers[0].client.refusal().unwrap().contains("net.role"));
    assert!(host.joined.is_empty());
}

/// Steps the server alone for `ticks`, its clients silent: what a server sees of clients that
/// dropped.
fn step_alone(host: &mut Host, ticks: std::ops::RangeInclusive<u64>) {
    for now in ticks {
        host.handle(now);
        host.session.run("sim.step", &json!({"ticks": 1})).unwrap();
        host.net.note_messages(now, &host.session);
        let replicas = capture(host.session.live().unwrap());
        host.history.insert(now, replicas.clone());
        host.net.send(now, host.session.current_world(), &replicas);
    }
}

/// Whether the client holds every entity of the server's world that does not move as the
/// server has it, and its environment.
fn document_equal(host: &Host, client: &NetClient) -> bool {
    let world = host.session.current_world();
    let movers = moving(world);
    world.environment == client.world().environment
        && world
            .entities()
            .filter(|e| !movers.contains(&e.id))
            .all(|e| client.world().entity(e.id) == Some(e))
}

/// A server whose master added `edits` crates and turned the weather, then played to tick
/// `tick` with nobody connected; then a player joins. Answers the ticks the join took until
/// the player's document was the server's, the reliable bytes the seat was sent by then, and
/// the wall-clock time of that stretch.
fn join_at(tick: u64, edits: u64) -> (u64, u64, std::time::Duration) {
    let (world, _, _) = world();
    let mut host = Host::new(world.clone());
    for i in 0..edits {
        let at = [(i % 50) as f64 * 4.0 - 100.0, (i / 50) as f64 * 4.0 - 100.0];
        host.session
            .run(
                "entity.add",
                &json!({"name": format!("crate {i}"), "at": at}),
            )
            .unwrap();
    }
    host.session
        .run(
            "environment.set",
            &json!({"rain": 0.5, "time_of_day_h": 18.0}),
        )
        .unwrap();
    let journal = total_journal(&host.session);
    host.net
        .sync_document(1, host.session.current_world(), Some("entity.add"), journal)
        .unwrap();
    let mut now = host.tick();
    while now < tick {
        let ticks = (tick - now).min(36_000);
        host.session
            .run("sim.step", &json!({"ticks": ticks}))
            .unwrap();
        now += ticks;
    }
    assert_eq!(host.tick(), tick);
    host.net.note_messages(tick, &host.session);
    host.net.connect(ClientId(1)).unwrap();
    let mut peers = vec![peer(
        1,
        NetClient::new(hello("late", Role::Player), world).unwrap(),
        clean(3),
        1,
    )];
    let started = std::time::Instant::now();
    let mut at = tick;
    while !(peers[0].client.state() == ClientState::Seated
        && document_equal(&host, &peers[0].client))
    {
        at += 1;
        assert!(
            at < tick + 600,
            "the player's document never became the server's"
        );
        run(&mut host, &mut peers, at..=at, |_, _, _| None);
    }
    let elapsed = started.elapsed();
    let bytes = host.net.seat_stats(1).unwrap().session_bytes;
    (at - tick, bytes, elapsed)
}

#[test]
fn a_join_at_tick_100000_costs_what_a_join_at_tick_1000_does() {
    let (early_ticks, early_bytes, early_time) = join_at(1_000, 120);
    let (late_ticks, late_bytes, late_time) = join_at(100_000, 120);
    println!(
        "join at tick 1000: {early_ticks} ticks, {early_bytes} bytes, {early_time:?}; \
         at tick 100000: {late_ticks} ticks, {late_bytes} bytes, {late_time:?}"
    );
    // Nothing is replayed: the join is the document's difference, whatever the hour. The
    // only difference is the clock each session packet carries, whose tick is a byte longer
    // past 16,384 (a variable-length integer): at most a byte a packet, and the welcome's.
    assert!(late_bytes >= early_bytes);
    assert!(
        late_bytes - early_bytes <= 2 * early_ticks + 2,
        "{early_bytes} {late_bytes}"
    );
    assert_eq!(early_ticks, late_ticks);
    assert!(
        early_bytes > 120 * 20,
        "the crates travelled: {early_bytes}"
    );
}

#[test]
fn a_dropped_player_returns_by_its_token_to_its_standing_character() {
    let (world, ids, _) = world();
    let mut host = Host::new(world.clone());
    let config = SessionConfig {
        timeout_ticks: 30,
        ..session_config()
    };
    host.net = NetServer::new(config, replication_config(), host.session.document()).unwrap();
    host.net.connect(ClientId(1)).unwrap();
    let mut peers = vec![peer(
        1,
        NetClient::new(hello("ana", Role::Player), world.clone()).unwrap(),
        clean(3),
        1,
    )];
    run(&mut host, &mut peers, 1..=90, |_, now, client| {
        (client.state() == ClientState::Seated).then(|| walk(0, now))
    });
    let token = peers[0].client.welcome().unwrap().token;
    let walked = host.history[&90][&ids[0]];
    assert!(
        walked.velocity_cms.iter().any(|v| v.abs() > 50),
        "it walked"
    );

    // It drops: no packet at all. The seat goes absent and the absent rule (neutral) stops
    // its character where it stood, as a journaled command of the server.
    step_alone(&mut host, 91..=200);
    assert_eq!(host.absent, vec![1]);
    assert_eq!(host.net.stats().absent_commands, 1);
    let still = host.history[&200][&ids[0]];
    assert_eq!(still.velocity_cms, [0, 0, 0], "it stands");
    assert_eq!(host.history[&199][&ids[0]].position_mm, still.position_mm);
    let journal = host.session.journal().unwrap();
    assert!(journal.entries.iter().any(|e| e.command == "sim.input"
        && e.params["entity"] == ids[0].0
        && e.params["forward"] == 0.0));

    // A line shown while the seat is away still shows when it returns: it comes with its
    // document.
    host.session
        .run(
            "message.show",
            &json!({"text": "Back so soon?", "seconds": 60}),
        )
        .unwrap();
    host.net.note_messages(200, &host.session);

    // A stranger with a made-up token is refused; the player's own token brings it back to
    // its seat and its character, on a new connection.
    host.net.connect(ClientId(2)).unwrap();
    host.net.connect(ClientId(3)).unwrap();
    let returning = Hello {
        token,
        ..hello("ana", Role::Player)
    };
    let stranger = Hello {
        token: token ^ 2,
        ..hello("eve", Role::Player)
    };
    let mut peers = vec![
        peer(
            2,
            NetClient::new(returning, world.clone()).unwrap(),
            clean(3),
            2,
        ),
        peer(
            3,
            NetClient::new(stranger, world.clone()).unwrap(),
            clean(3),
            3,
        ),
    ];
    run(&mut host, &mut peers, 201..=320, |index, now, client| {
        (index == 0 && client.state() == ClientState::Seated).then(|| walk(0, now))
    });
    assert_eq!(peers[0].client.state(), ClientState::Seated);
    let welcome = peers[0].client.welcome().unwrap();
    assert_eq!((welcome.seat, welcome.owned.clone()), (1, vec![ids[0]]));
    let messages = peers[0].client.messages_json(None);
    let messages = messages.as_array().unwrap();
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert_eq!(messages[0]["text"], "Back so soon?");
    assert_eq!(peers[0].client.state_json()["notices_received"], 1);
    assert_eq!(peers[1].client.state(), ClientState::Refused);
    assert!(peers[1].client.refusal().unwrap().contains("token"));
    let seats = host.net.seats();
    assert_eq!(seats.len(), 1);
    assert_eq!(seats[0].2, SeatState::Connected);
    // It walks again from where it stood.
    let moved = host.history[&320][&ids[0]];
    assert!(moved.velocity_cms.iter().any(|v| v.abs() > 50));
    assert_ne!(moved.position_mm, still.position_mm);
}

#[test]
fn an_absent_seat_is_given_up_after_its_keep_and_the_remove_rule_frees_a_character() {
    let (world, ids, _) = world();
    let mut host = Host::new(world.clone());
    let config = SessionConfig {
        timeout_ticks: 30,
        absent: AbsentRule::Remove,
        absent_keep_ticks: 120,
        ..session_config()
    };
    host.net = NetServer::new(config, replication_config(), host.session.document()).unwrap();
    host.net.connect(ClientId(1)).unwrap();
    host.net.connect(ClientId(2)).unwrap();
    let mut peers = vec![
        peer(
            1,
            NetClient::new(hello("ana", Role::Player), world.clone()).unwrap(),
            clean(3),
            1,
        ),
        peer(
            2,
            NetClient::new(hello("bo", Role::Player), world.clone()).unwrap(),
            clean(3),
            2,
        ),
    ];
    run(&mut host, &mut peers, 1..=60, |index, now, client| {
        (client.state() == ClientState::Seated).then(|| walk(index, now))
    });
    let token = peers[0].client.welcome().unwrap().token;
    // Ana drops; Bo plays on. Ana's character is taken out of the world, and Bo is told.
    let mut bo = vec![peers.remove(1)];
    run(&mut host, &mut bo, 61..=150, |_, now, client| {
        (client.state() == ClientState::Seated).then(|| walk(1, now))
    });
    assert_eq!(host.absent, vec![1]);
    assert!(host.session.current_world().entity(ids[0]).is_none());
    assert!(bo[0].client.world().entity(ids[0]).is_none());
    // Ana returns within the keep: her character is gone, so she is given the free one.
    host.net.connect(ClientId(3)).unwrap();
    let returning = Hello {
        token,
        ..hello("ana", Role::Player)
    };
    bo.push(peer(
        3,
        NetClient::new(returning, world.clone()).unwrap(),
        clean(3),
        3,
    ));
    run(&mut host, &mut bo, 151..=200, |_, _, _| None);
    let welcome = bo[1].client.welcome().unwrap();
    assert_eq!((welcome.seat, welcome.owned.clone()), (1, vec![ids[2]]));
    // Bo drops, and waits longer than the keep: his seat is given up and his token is dead.
    let token = bo[0].client.welcome().unwrap().token;
    let mut ana = vec![bo.remove(1)];
    run(&mut host, &mut ana, 201..=420, |_, _, _| None);
    assert_eq!(host.gone, vec![2]);
    assert_eq!(host.net.stats().seats_given_up, 1);
    host.net.connect(ClientId(4)).unwrap();
    let late = Hello {
        token,
        ..hello("bo", Role::Player)
    };
    ana.push(peer(4, NetClient::new(late, world).unwrap(), clean(3), 4));
    run(&mut host, &mut ana, 421..=480, |_, _, _| None);
    assert_eq!(ana[1].client.state(), ClientState::Refused);
    let state = host.net.state_json(480);
    assert_eq!(state["absent_rule"], "remove");
    assert_eq!(state["seats_given_up"], 1);
}

#[test]
fn a_host_that_plays_a_character_itself_keeps_it_from_its_seats() {
    let (world, ids, _) = world();
    let mut host = Host::new(world.clone());
    host.net = NetServer::new(
        session_config(),
        replication_config(),
        host.session.document(),
    )
    .unwrap();
    // The window that serves plays the first character with its own input.
    host.net.set_host_characters(&[ids[0]]);
    host.net.connect(ClientId(1)).unwrap();
    host.net.connect(ClientId(2)).unwrap();
    let mut peers = vec![
        peer(
            1,
            NetClient::new(hello("ana", Role::Player), world.clone()).unwrap(),
            clean(3),
            1,
        ),
        peer(
            2,
            NetClient::new(hello("bo", Role::Player), world.clone()).unwrap(),
            clean(3),
            2,
        ),
    ];
    run(&mut host, &mut peers, 1..=60, |_, _, _| None);
    assert_eq!(
        peers[0].client.welcome().unwrap().owned,
        vec![ids[1]],
        "the host's character is not given away"
    );
    assert_eq!(peers[1].client.welcome().unwrap().owned, vec![ids[2]]);
    // The host keeps nothing any more: the next seat is given the first character.
    host.net.set_host_characters(&[]);
    host.net.connect(ClientId(3)).unwrap();
    peers.push(peer(
        3,
        NetClient::new(hello("cy", Role::Player), world).unwrap(),
        clean(3),
        3,
    ));
    run(&mut host, &mut peers, 61..=120, |_, _, _| None);
    assert_eq!(peers[2].client.welcome().unwrap().owned, vec![ids[0]]);
}

#[test]
fn the_interest_hash_finds_a_difference_nothing_else_would_and_repairs_it() {
    let (world, ids, _) = world();
    let mut host = Host::new(world.clone());
    let config = SessionConfig {
        check_ticks: 30,
        ..session_config()
    };
    host.net = NetServer::new(config, replication_config(), host.session.document()).unwrap();
    let mut peers = two_players(&mut host, &world, 3);
    // The first walks, the second stands still: nothing of it is sent again once its client
    // holds it.
    run(&mut host, &mut peers, 1..=300, |index, now, client| {
        (index == 0 && client.state() == ClientState::Seated).then(|| walk(0, now))
    });
    let stats = host.net.seat_stats(1).unwrap().clone();
    assert!(stats.checks_sent >= 8, "{stats:?}");
    assert!(stats.checks_matched >= 8, "{stats:?}");
    assert_eq!((stats.checks_differed, stats.repairs), (0, 0), "{stats:?}");
    assert_eq!(peers[0].client.stats().checks_differed, 0);

    // A difference put in by hand: the first player's client holds the standing one five
    // metres off. No packet would ever correct it: the entity has no news.
    let held = *peers[0].client.replication().held(ids[1]).unwrap();
    let mut wrong = held.replica;
    wrong.position_mm[0] += 5000;
    assert!(peers[0].client.replication_mut().overwrite(ids[1], wrong));
    run(&mut host, &mut peers, 301..=420, |index, now, client| {
        (index == 0 && client.state() == ClientState::Seated).then(|| walk(0, now))
    });
    let stats = host.net.seat_stats(1).unwrap().clone();
    assert!(stats.checks_differed >= 2, "{stats:?}");
    assert_eq!(stats.repairs, 1, "{stats:?}");
    // Repaired: the client holds the server's state again, and the checks agree since.
    let held = peers[0].client.replication().held(ids[1]).unwrap();
    assert_eq!(held.replica, host.history[&held.tick][&ids[1]]);
    let matched = stats.checks_matched;
    run(&mut host, &mut peers, 421..=540, |index, now, client| {
        (index == 0 && client.state() == ClientState::Seated).then(|| walk(0, now))
    });
    let stats = host.net.seat_stats(1).unwrap().clone();
    assert!(stats.checks_matched >= matched + 3, "{stats:?}");
    assert_eq!(stats.repairs, 1, "{stats:?}");
    let state = host.net.state_json(540);
    assert_eq!(state["seats"][0]["interest"]["repairs"], 1);
    // The other seat never differed.
    let other = host.net.seat_stats(2).unwrap();
    assert_eq!((other.checks_differed, other.repairs), (0, 0));
}

#[test]
fn over_lossy_links_the_interest_checks_agree_or_repair_without_harm() {
    let (world, _, _) = world();
    let mut host = Host::new(world.clone());
    let config = SessionConfig {
        check_ticks: 30,
        ..session_config()
    };
    host.net = NetServer::new(config, replication_config(), host.session.document()).unwrap();
    host.net.connect(ClientId(1)).unwrap();
    host.net.connect(ClientId(2)).unwrap();
    let mut peers = vec![
        peer(
            1,
            NetClient::new(hello("ana", Role::Player), world.clone()).unwrap(),
            lossy(),
            1,
        ),
        peer(
            2,
            NetClient::new(hello("bo", Role::Player), world.clone()).unwrap(),
            lossy(),
            2,
        ),
    ];
    run(&mut host, &mut peers, 1..=900, |index, now, client| {
        (client.state() == ClientState::Seated).then(|| walk(index, now))
    });
    for seat in [1, 2] {
        let s = host.net.seat_stats(seat).unwrap();
        println!(
            "seat {seat} over a lossy link: {} checks sent, {} matched, {} differed, {} repairs",
            s.checks_sent, s.checks_matched, s.checks_differed, s.repairs
        );
        assert!(s.checks_matched > s.checks_differed, "{s:?}");
    }
}

/// The world of `world()` with a launcher and health on every character.
fn armed_world() -> (World, [EntityId; 3], EntityId) {
    let (mut world, ids, crate_id) = world();
    for id in ids {
        let entity = world.entity_mut(id).unwrap();
        entity
            .components
            .push(Component::Launcher(Launcher::default()));
        entity.components.push(Component::Health(Health::default()));
    }
    (world, ids, crate_id)
}

/// The health the server's running world gives a character.
fn health(host: &Host, id: EntityId) -> f64 {
    host.session
        .current_world()
        .entity(id)
        .and_then(|e| e.health())
        .map(|h| h.current)
        .unwrap()
}

/// Ana shoots once at Bo, who runs across her line, aiming at where her screen shows him;
/// Cy stands far away. `latency` ticks each way, `max_rewind` the server's cap. Answers the
/// host after the shot's flight, the peers, and the character ids.
fn shoot(latency: u64, max_rewind: u64) -> (Host, Vec<Peer>, [EntityId; 3]) {
    let (world, ids, _) = armed_world();
    let mut host = Host::new(world.clone());
    let config = SessionConfig {
        max_rewind_ticks: max_rewind,
        shot_reach_m: 60,
        ..session_config()
    };
    host.net = NetServer::new(config, replication_config(), host.session.document()).unwrap();
    let mut peers = Vec::new();
    for (conn, name) in ["ana", "bo", "cy"].into_iter().enumerate() {
        let conn = conn as u32 + 1;
        host.net.connect(ClientId(conn)).unwrap();
        let client = NetClient::new(hello(name, Role::Player), world.clone()).unwrap();
        let mut p = peer(conn, client, clean(latency), u64::from(conn) * 7);
        p.lead = latency + 1;
        peers.push(p);
    }
    let (shooter, target) = (ids[0], ids[1]);
    const FIRE_AT: u64 = 150;
    run(
        &mut host,
        &mut peers,
        1..=FIRE_AT + 40,
        |index, now, client| {
            if client.state() != ClientState::Seated {
                return None;
            }
            let mut input = Map::new();
            match index {
                // Bo runs north, across Ana's line to him, which runs east.
                1 => {
                    input.insert("forward".into(), json!(1.0));
                    input.insert("run".into(), json!(true));
                    input.insert("yaw_deg".into(), json!(0.0));
                }
                0 => {
                    let render = client.render_tick();
                    let timeline = client.timeline();
                    let (Some(me), Some(him)) = (
                        timeline.pose(shooter, render),
                        timeline.pose(target, render),
                    ) else {
                        return None;
                    };
                    let (dx, dz) = (
                        him.position[0] - me.position[0],
                        him.position[2] - me.position[2],
                    );
                    let dy = him.position[1] + 1.2 - (me.position[1] + 1.6);
                    let yaw = gamecraft_math::yaw_of(dx, dz).unwrap();
                    let pitch = dy.atan2(dx.hypot(dz)).to_degrees();
                    input.insert("yaw_deg".into(), json!(yaw));
                    input.insert("pitch_deg".into(), json!(pitch));
                    input.insert("fire".into(), json!(now == FIRE_AT));
                    input.insert("view_tick".into(), json!(render));
                }
                _ => {}
            }
            Some(input)
        },
    );
    (host, peers, ids)
}

#[test]
fn a_shot_at_a_running_character_hits_as_the_shooter_saw_it_and_only_within_the_cap() {
    // 100 ms each way: the shot is rewound to what Ana's screen showed, and it hits.
    let (host, peers, ids) = shoot(6, 24);
    assert_eq!(host.compensated.len(), 1, "{:?}", host.compensated);
    let (seat, shooter, outcome, met) = host.compensated[0];
    assert_eq!(
        (seat, shooter, outcome, met),
        (1, ids[0], "hit", Some(ids[1]))
    );
    assert!(health(&host, ids[1]) < 100.0, "Bo was hit");
    assert_eq!(host.net.stats().rewinds_hit, 1);
    // The placement is journaled: the server's run still replays to its hash.
    let journal = host.session.journal().unwrap();
    assert!(
        journal
            .entries
            .iter()
            .any(|e| e.command == "projectile.place")
    );
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);

    // The same shot without the rewind misses: Bo ran on more than a body's width.
    let (host, _, ids) = shoot(6, 0);
    assert!(host.compensated.is_empty());
    assert_eq!(
        health(&host, ids[1]),
        100.0,
        "without the rewind the round misses"
    );

    // At 200 ms each way the screen is older than the cap: not rewound, and it misses.
    let (host, _, ids) = shoot(12, 24);
    assert_eq!(host.compensated.len(), 1);
    assert_eq!(host.compensated[0].2, "refused");
    assert_eq!(host.net.stats().rewinds_refused, 1);
    assert_eq!(health(&host, ids[1]), 100.0);
    let _ = peers;
}

#[test]
fn a_shot_and_a_sound_reach_only_the_clients_within_their_reach() {
    let (host, mut peers, ids) = shoot(3, 24);
    let shots = |peer: &mut Peer| -> Vec<gamecraft_net::NetEvent> {
        peer.client
            .take_events()
            .into_iter()
            .filter(|e| e.kind == "shot")
            .collect()
    };
    // Bo, a few metres away, hears Ana's shot once; Cy, far beyond the 60 m a shot reaches
    // here, does not; Ana draws her own at once and is not told of it.
    let bo = shots(&mut peers[1]);
    assert_eq!(bo.len(), 1, "{bo:?}");
    assert_eq!(bo[0].entity, Some(ids[0]));
    assert_eq!(bo[0].reach_m, 60.0);
    assert!(shots(&mut peers[2]).is_empty());
    assert!(shots(&mut peers[0]).is_empty());
    assert_eq!(host.net.seat_stats(1).unwrap().events_sent, 0);

    // A game master rings a bell at the crate: 60 dB carries about 32 m, to Ana and Bo and
    // not to Cy.
    let (world, ids, crate_id) = armed_world();
    let mut host = Host::new(world.clone());
    host.session
        .run("sound.set", &json!({"enabled": true}))
        .unwrap();
    let mut peers = Vec::new();
    for (conn, (name, role)) in [
        ("ana", Role::Player),
        ("bo", Role::Player),
        ("cy", Role::Player),
        ("gm", Role::GameMaster),
    ]
    .into_iter()
    .enumerate()
    {
        let conn = conn as u32 + 1;
        host.net.connect(ClientId(conn)).unwrap();
        let client = NetClient::new(hello(name, role), world.clone()).unwrap();
        peers.push(peer(conn, client, clean(3), u64::from(conn)));
    }
    run(&mut host, &mut peers, 1..=60, |index, now, client| {
        if index == 3 && now == 30 {
            client
                .request(
                    "sound.emit",
                    json!({"entity": crate_id.0, "level_db": 60.0, "event": "bell.ring"}),
                )
                .unwrap();
        }
        None
    });
    assert!(
        peers[3].replies.iter().all(|(_, r)| r.is_ok()),
        "{:?}",
        peers[3].replies
    );
    let sounds = |peer: &mut Peer| -> Vec<gamecraft_net::NetEvent> {
        peer.client
            .take_events()
            .into_iter()
            .filter(|e| e.kind == "sound")
            .collect()
    };
    for heard in [0, 1] {
        let got = sounds(&mut peers[heard]);
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].data["event"], "bell.ring");
        assert!((got[0].reach_m - 31.623).abs() < 0.01, "{}", got[0].reach_m);
    }
    assert!(sounds(&mut peers[2]).is_empty());
    assert_eq!(gamecraft_net::audible_reach_m(30.0), 1.0);
    assert_eq!(gamecraft_net::audible_reach_m(f64::NAN), 0.0);

    // A voice is a sound event too, and its data says the kind (2026-12-30): a client tells a
    // cry from a bell. Ana cries out: 60 dB carries about 32 m, to Bo 10 m away and to nobody
    // else; Ana's own is not sent to her, as her shot was not.
    let cries = |peer: &mut Peer| -> Vec<gamecraft_net::NetEvent> {
        peer.client
            .take_events()
            .into_iter()
            .filter(|e| e.kind == "sound")
            .collect()
    };
    run(&mut host, &mut peers, 61..=120, |index, now, client| {
        if index == 3 && now == 90 {
            client
                .request(
                    "sound.emit",
                    json!({"entity": ids[0].0, "kind": "voice", "level_db": 60.0,
                           "event": "hurt.groan"}),
                )
                .unwrap();
        }
        None
    });
    assert!(
        peers[3].replies.iter().all(|(_, r)| r.is_ok()),
        "{:?}",
        peers[3].replies
    );
    let got = cries(&mut peers[1]);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].entity, Some(ids[0]));
    assert!((got[0].reach_m - 31.623).abs() < 0.01, "{}", got[0].reach_m);
    assert_eq!(got[0].data["kind"], "voice");
    assert_eq!(got[0].data["event"], "hurt.groan");
    assert!(cries(&mut peers[0]).is_empty(), "her own: not sent to her");
    assert!(cries(&mut peers[2]).is_empty(), "Cy is beyond its reach");

    // A sound at a point (2026-12-31) goes the same way, of nobody: to who is near it.
    run(&mut host, &mut peers, 121..=180, |index, now, client| {
        if index == 3 && now == 150 {
            client
                .request(
                    "sound.emit",
                    json!({"at": [60.0, 1.0, 50.0], "level_db": 60.0}),
                )
                .unwrap();
        }
        None
    });
    let got = cries(&mut peers[0]);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].entity, None);
    assert_eq!(got[0].at, [60.0, 1.0, 50.0]);
}

/// What goes off (`docs/design/burst.md`) is told to who is near, the one whose doing it was
/// among them: nobody draws it before the server says it. Its fragments are not told.
#[test]
fn a_burst_reaches_the_clients_near_it_and_the_one_who_did_it() {
    let (world, ids, _) = armed_world();
    let mut host = Host::new(world.clone());
    let config = SessionConfig {
        shot_reach_m: 60,
        ..session_config()
    };
    host.net = NetServer::new(config, replication_config(), host.session.document()).unwrap();
    let mut peers = Vec::new();
    for (conn, (name, role)) in [
        ("ana", Role::Player),
        ("bo", Role::Player),
        ("cy", Role::Player),
        ("gm", Role::GameMaster),
    ]
    .into_iter()
    .enumerate()
    {
        let conn = conn as u32 + 1;
        host.net.connect(ClientId(conn)).unwrap();
        let client = NetClient::new(hello(name, role), world.clone()).unwrap();
        peers.push(peer(conn, client, clean(3), u64::from(conn)));
    }
    let of = json!({"fragments": {"count": 20, "mass_kg": 0.0005, "speed_mps": 300,
        "ballistic_coefficient": 5, "damage_per_joule": 0},
        "effect": "dust", "sound": {"level_db": 40, "event": "big.bang"}});
    run(&mut host, &mut peers, 1..=60, |index, now, client| {
        if index == 3 && now == 30 {
            client
                .request(
                    "burst.set_off",
                    json!({"at": [60.0, 1.0, 50.0], "who": ids[0].0, "burst": of}),
                )
                .unwrap();
        }
        None
    });
    assert!(
        peers[3].replies.iter().all(|(_, r)| r.is_ok()),
        "{:?}",
        peers[3].replies
    );
    for (index, told) in [(0, 1), (1, 1), (2, 0)] {
        let got = peers[index].client.take_events();
        assert_eq!(got.len(), told, "{index}: {got:?}");
        let Some(event) = got.first() else { continue };
        assert_eq!(event.kind, "burst");
        assert_eq!(event.entity, None);
        assert_eq!(event.at, [60.0, 1.0, 50.0]);
        assert_eq!(event.reach_m, 60.0, "as far as a shot is seen");
        assert_eq!(
            event.data,
            json!({"by": "command", "who": ids[0].0, "effect": "dust",
                   "event": "big.bang", "level_db": 40.0})
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Messages and roles (2026-12-10)

/// The world of [`world`] with `first` and `second` tagged `player`: what `tag:player`
/// reaches.
fn tagged_world() -> (World, [EntityId; 3], EntityId) {
    let (mut world, ids, crate_id) = world();
    for id in &ids[..2] {
        world
            .entity_mut(*id)
            .unwrap()
            .components
            .push(Component::Tags(Tags {
                tags: vec!["player".to_string()],
            }));
    }
    (world, ids, crate_id)
}

/// The words of the notices, in their order.
fn words(notices: &[gamecraft_net::Notice]) -> Vec<&str> {
    notices.iter().map(|notice| notice.text.as_str()).collect()
}

/// The server's `net.state` of one seat.
fn seat_json(state: &Value, seat: u32) -> Value {
    state["seats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["seat"] == seat)
        .unwrap()
        .clone()
}

/// A message reaches the seats whose characters its `to` selects and nobody else; a game
/// master and a spectator see every message; each seat is given each once; a seat that joins
/// while a message still shows is sent it; and what is over leaves the client's list.
#[test]
fn a_message_reaches_the_seats_it_is_for_and_a_master_and_a_spectator_see_every_one() {
    let (world, ids, _) = tagged_world();
    let mut host = Host::new(world.clone());
    let mut peers = Vec::new();
    for (conn, (name, role)) in [
        ("ana", Role::Player),
        ("bo", Role::Player),
        ("cy", Role::Player),
        ("gil", Role::GameMaster),
        ("mia", Role::Spectator),
    ]
    .into_iter()
    .enumerate()
    {
        let conn = conn as u32 + 1;
        host.net.connect(ClientId(conn)).unwrap();
        let client = NetClient::new(hello(name, role), world.clone()).unwrap();
        peers.push(peer(conn, client, clean(3), u64::from(conn)));
    }
    run(&mut host, &mut peers, 1..=30, |_, _, _| None);
    assert_eq!(peers[1].client.welcome().unwrap().owned, vec![ids[1]]);

    // A game master's line for every character tagged `player`, a request over the channel...
    let asked = peers[3]
        .client
        .request(
            "message.show",
            json!({"text": "Keepers, to the hearth.", "to": "tag:player", "role": "objective"}),
        )
        .unwrap();
    run(&mut host, &mut peers, 31..=60, |_, _, _| None);
    assert!(
        peers[3]
            .replies
            .iter()
            .any(|(id, result)| *id == asked && result.is_ok()),
        "{:?}",
        peers[3].replies
    );
    // ...and the host's own line for Bo alone, as `serve` runs one from standard input.
    host.session
        .run(
            "message.show",
            &json!({"text": "Bo, take the ember.", "to": ids[1].0}),
        )
        .unwrap();
    run(&mut host, &mut peers, 61..=110, |_, _, _| None);

    let taken: Vec<Vec<gamecraft_net::Notice>> =
        peers.iter_mut().map(|p| p.client.take_notices()).collect();
    let all = ["Keepers, to the hearth.", "Bo, take the ember."];
    assert_eq!(
        words(&taken[0]),
        ["Keepers, to the hearth."],
        "Ana is tagged and is not Bo"
    );
    assert_eq!(words(&taken[1]), all, "Bo is tagged and is Bo");
    assert!(
        words(&taken[2]).is_empty(),
        "Cy has neither the tag nor the name"
    );
    assert_eq!(words(&taken[3]), all, "a game master sees every message");
    assert_eq!(words(&taken[4]), all, "and so does a spectator");

    // What travelled is what `message.show` answers: who it is for and whom it reached.
    let first = &taken[1][0];
    assert_eq!(first.to, Some(Recipient::Tag("player".to_string())));
    assert_eq!(first.recipients, Some(vec![ids[0], ids[1]]));
    assert_eq!(first.role.as_deref(), Some("objective"));
    let shown = host.session.messages_since(0);
    assert_eq!(shown.len(), 2);
    assert_eq!(first.until_tick, shown[0].until_tick);
    assert_eq!(taken[1][1].until_tick, shown[1].until_tick);
    assert_eq!(first.until_s - first.shown_at_s, 5.0);
    assert_eq!(taken[1][1].recipients, Some(vec![ids[1]]));
    assert_eq!(taken[1][1].role, None);

    // Each once: to take again is to take nothing.
    for p in &mut peers {
        assert!(p.client.take_notices().is_empty());
    }

    // A client's list is `sim.state`'s, with the time each has left.
    let bo = peers[1].client.state_json();
    assert_eq!(bo["seat_role"], "player");
    assert_eq!(bo["notices_received"], 2);
    let messages = bo["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["text"], "Keepers, to the hearth.");
    assert_eq!(messages[0]["to"], "tag:player");
    assert_eq!(messages[0]["recipients"], json!([ids[0].0, ids[1].0]));
    assert_eq!(messages[0]["role"], "objective");
    assert_eq!(messages[1]["text"], "Bo, take the ember.");
    assert_eq!(messages[1]["to"], ids[1].0);
    assert_eq!(messages[1]["recipients"], json!([ids[1].0]));
    let left = messages[1]["left_s"].as_f64().unwrap();
    assert!((0.0..=5.0).contains(&left), "{left}");
    // Only what a character sees: Bo's own line is not Ana's.
    assert_eq!(
        peers[1]
            .client
            .messages_json(Some(ids[0]))
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        peers[1]
            .client
            .messages_json(Some(ids[1]))
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // The server counted: per seat what it was sent, in all what was shown.
    let state = host.net.state_json(110);
    assert_eq!(state["notices"], 2);
    assert_eq!(state["role_changes"], 0);
    for (index, sent) in [1, 2, 0, 2, 2].into_iter().enumerate() {
        let seat = peers[index].client.welcome().unwrap().seat;
        assert_eq!(
            seat_json(&state, seat)["notices_sent"],
            sent,
            "peer {index}"
        );
    }

    // A seat that joins while both still show is sent them, after its document.
    host.net.connect(ClientId(6)).unwrap();
    peers.push(peer(
        6,
        NetClient::new(hello("late", Role::Spectator), world.clone()).unwrap(),
        clean(3),
        6,
    ));
    run(&mut host, &mut peers, 111..=140, |_, _, _| None);
    assert_eq!(words(&peers[5].client.take_notices()), all);
    assert_eq!(
        seat_json(&host.net.state_json(140), 6)["notices_sent"],
        2,
        "nothing else was shown since"
    );

    // Five seconds after they were shown they are over.
    run(&mut host, &mut peers, 141..=420, |_, _, _| None);
    for p in &mut peers {
        assert!(
            p.client.messages_json(None).as_array().unwrap().is_empty(),
            "over after five seconds"
        );
        assert!(p.client.take_notices().is_empty());
    }
    assert_eq!(host.net.state_json(420)["notices"], 2);
}

/// Over links that lose a tenth of their frames both ways, every message reaches every seat
/// exactly once and in the order it was shown, through forty ticks in which a link loses
/// everything: the reliable channel sends a lost one again until it is acknowledged.
#[test]
fn over_a_lossy_link_every_message_arrives_exactly_once_in_order_and_after_a_blackout() {
    let (world, _, _) = world();
    let mut host = Host::new(world.clone());
    let mut peers = Vec::new();
    for (conn, (name, role)) in [
        ("ana", Role::Player),
        ("bo", Role::Player),
        ("gil", Role::GameMaster),
    ]
    .into_iter()
    .enumerate()
    {
        let conn = conn as u32 + 1;
        host.net.connect(ClientId(conn)).unwrap();
        let client = NetClient::new(hello(name, role), world.clone()).unwrap();
        peers.push(peer(conn, client, lossy(), u64::from(conn) * 13));
    }
    run(&mut host, &mut peers, 1..=20, |_, _, _| None);

    // The host's own line every eleven ticks and the master's every seven, for two hundred
    // ticks; Bo's link from the server loses everything for forty ticks in the middle.
    const LAST: u64 = 220;
    const DARK: std::ops::RangeInclusive<u64> = 90..=130;
    let mut shown: u64 = 0;
    for now in 21..=LAST {
        if now % 11 == 0 {
            host.session
                .run(
                    "message.show",
                    &json!({"text": format!("host line {now}"), "seconds": 120}),
                )
                .unwrap();
            shown += 1;
        }
        run(&mut host, &mut peers, now..=now, |index, now, client| {
            if index == 2 && now % 7 == 0 && client.state() == ClientState::Seated {
                client
                    .request(
                        "message.show",
                        json!({"text": format!("master line {now}"), "seconds": 120}),
                    )
                    .unwrap();
                shown += 1;
            }
            None
        });
        peers[1].down.set_profile(if DARK.contains(&now) {
            Profile {
                loss_per_mille: 1000,
                ..lossy()
            }
        } else {
            lossy()
        });
    }
    // Time for what was lost to be sent again and acknowledged.
    run(&mut host, &mut peers, LAST + 1..=520, |_, _, _| None);

    let expected: Vec<String> = host
        .session
        .messages_since(0)
        .into_iter()
        .map(|m| m.text)
        .collect();
    assert_eq!(expected.len() as u64, shown);
    assert!(expected.iter().any(|t| t.starts_with("host")));
    assert!(expected.iter().any(|t| t.starts_with("master")));
    let lost: u64 = peers
        .iter()
        .map(|p| p.down.stats().lost + p.up.stats().lost)
        .sum();
    assert!(lost > 20, "the links lost {lost} frames");
    for (index, p) in peers.iter_mut().enumerate() {
        let got: Vec<String> = p
            .client
            .take_notices()
            .into_iter()
            .map(|n| n.text)
            .collect();
        assert_eq!(got, expected, "peer {index}");
        assert!(p.client.take_notices().is_empty(), "each once");
        assert_eq!(p.client.state_json()["notices_received"], shown);
    }
    assert_eq!(host.net.stats().notices, shown);
    assert_eq!(host.net.stats().notices_dropped, 0);
    let state = host.net.state_json(520);
    let bo = seat_json(&state, 2);
    assert!(
        bo["channel"]["units_resent"].as_u64().unwrap() > 0,
        "the blackout cost resends: {bo}"
    );
    for p in &peers {
        let seat = p.client.welcome().unwrap().seat;
        assert_eq!(seat_json(&state, seat)["notices_sent"], shown);
    }
}

/// A role the host gives reaches the seat in the next packet, and so within one packet
/// interval; a spectator made a player is told its character too; and over a link that loses
/// everything for a while the message is sent again until it is acknowledged.
#[test]
fn a_role_change_reaches_the_seat_within_a_packet_interval_lost_packets_or_not() {
    let (world, ids, _) = world();
    let mut host = Host::new(world.clone());
    let mut peers = Vec::new();
    for (conn, (name, role)) in [
        ("ana", Role::Player),
        ("mia", Role::Spectator),
        ("gil", Role::Spectator),
    ]
    .into_iter()
    .enumerate()
    {
        let conn = conn as u32 + 1;
        host.net.connect(ClientId(conn)).unwrap();
        let client = NetClient::new(hello(name, role), world.clone()).unwrap();
        peers.push(peer(conn, client, clean(3), u64::from(conn)));
    }
    run(&mut host, &mut peers, 1..=40, |_, _, _| None);
    let seats: Vec<u32> = peers
        .iter()
        .map(|p| p.client.welcome().unwrap().seat)
        .collect();
    assert_eq!(seats, [1, 2, 3]);
    for p in &peers {
        assert_eq!(p.client.state_json()["role_changes"], 0);
    }

    // Mia is made a game master: the message leaves in the next packet, and three ticks of
    // latency later her client reports it.
    host.net.set_role(2, Role::GameMaster).unwrap();
    let before = host.net.seat_stats(2).unwrap().session_packets;
    run(&mut host, &mut peers, 41..=41, |_, _, _| None);
    assert_eq!(
        host.net.seat_stats(2).unwrap().session_packets,
        before + 1,
        "the role left in the next packet"
    );
    assert_eq!(
        peers[1].client.state_json()["seat_role"],
        "spectator",
        "still on the way"
    );
    run(&mut host, &mut peers, 42..=44, |_, _, _| None);
    assert_eq!(peers[1].client.welcome().unwrap().role, Role::GameMaster);
    let mia = peers[1].client.state_json();
    assert_eq!(mia["seat_role"], "game_master");
    assert_eq!(mia["role_changes"], 1);
    assert_eq!(peers[0].client.state_json()["seat_role"], "player");
    assert_eq!(peers[2].client.state_json()["seat_role"], "spectator");

    // Gil is made a player: given the first free character, and told both.
    host.net.set_role(3, Role::Player).unwrap();
    run(&mut host, &mut peers, 45..=48, |_, _, _| None);
    let gil = peers[2].client.state_json();
    assert_eq!(gil["seat_role"], "player");
    assert_eq!(gil["entities"], json!([ids[1].0]));
    assert_eq!(gil["role_changes"], 1);
    assert_eq!(peers[2].client.welcome().unwrap().owned, vec![ids[1]]);
    assert_eq!(
        host.net.seats().iter().find(|s| s.0 == 3).unwrap().1,
        Role::Player
    );

    // Ana is made a spectator while her link from the server loses everything: nothing comes
    // through, and three ticks after the link is whole again her client reports it, from a
    // message sent again.
    peers[0].down.set_profile(Profile {
        loss_per_mille: 1000,
        ..clean(3)
    });
    host.net.set_role(1, Role::Spectator).unwrap();
    run(&mut host, &mut peers, 49..=80, |_, _, _| None);
    assert_eq!(
        peers[0].client.state_json()["seat_role"],
        "player",
        "nothing came through"
    );
    assert!(peers[0].down.stats().lost >= 3);
    peers[0].down.set_profile(clean(3));
    let mut at = 80;
    while peers[0].client.state_json()["seat_role"] != "spectator" {
        at += 1;
        assert!(
            at <= 80 + 12 + 3 + 2,
            "not by tick {at}: a message sent again takes the resend time and the latency"
        );
        run(&mut host, &mut peers, at..=at, |_, _, _| None);
    }
    assert_eq!(peers[0].client.welcome().unwrap().role, Role::Spectator);
    assert_eq!(peers[0].client.state_json()["role_changes"], 1);
    assert_eq!(host.net.stats().role_changes, 3);
    let state = host.net.state_json(at);
    assert_eq!(state["role_changes"], 3);
    assert_eq!(seat_json(&state, 1)["role_changes"], 1);
    let roles: Vec<&str> = host.net.seats().iter().map(|seat| seat.1.name()).collect();
    assert_eq!(roles, ["spectator", "game_master", "player"]);
    assert!(
        seat_json(&state, 1)["channel"]["units_resent"]
            .as_u64()
            .unwrap()
            >= 1,
        "the message was sent again until it was acknowledged"
    );
}

/// A client whose host steps it every twenty ticks, over a link of seven ticks each way: its
/// round trip is counted at the tick it is at when it next sends, in the server's ticks, and
/// the count before stands from the answer's arrival to that send. A client cannot be at a
/// tick between two of its frames: counted at the tick its last frame ended at, a frame's
/// time is left out (here all twenty ticks: the answer came at the tick of the request), and
/// a window's lead with it.
#[test]
fn a_client_that_steps_between_frames_measures_its_round_trip_at_its_next_send() {
    let document = World::new("m", 1);
    let mut server = NetServer::new(session_config(), ServerConfig::default(), &document).unwrap();
    let conn = ClientId(1);
    server.connect(conn).unwrap();
    let mut client = NetClient::new(hello("watcher", Role::Spectator), document.clone()).unwrap();
    let slow = Profile {
        latency_ticks: 7,
        ..Profile::default()
    };
    let mut up = Loopback::new(slow, 51);
    let mut down = Loopback::new(slow, 52);
    let none: BTreeMap<EntityId, Replica> = BTreeMap::new();
    // Each of the client's sends: the tick, where it is in the handshake, and the round trip
    // it counted before and after.
    let mut sends = Vec::new();
    for now in 1..=130 {
        while let Some(frame) = up.receive(now) {
            server.receive(now, conn, &frame, &document).unwrap();
        }
        for (to, frame) in server.send(now, &document, &none) {
            assert_eq!(to, conn);
            down.send(now, frame).unwrap();
        }
        if now % 20 == 10 {
            while let Some(frame) = down.receive(now) {
                client.receive(&frame).unwrap();
            }
            let before = client.rtt_ticks();
            for frame in client.send(now, None).unwrap() {
                up.send(now, frame).unwrap();
            }
            sends.push((now, client.state(), before, client.rtt_ticks()));
        }
    }
    let seated = ClientState::Seated;
    assert_eq!(
        sends,
        vec![
            (10, ClientState::Connecting, None, None),
            // Seated at 30, where it asks; the answer to that is back at 44.
            (30, seated, None, None),
            // Counted at 50, the tick it is at when it next sends: twenty, of which seven
            // were the wait for this frame.
            (50, seated, None, Some(20)),
            (70, seated, Some(20), Some(20)),
            // The answer to the request of 70 is back at 84: the twenty counted before
            // stand until the send of 90.
            (90, seated, Some(20), Some(20)),
            (110, seated, Some(20), Some(20)),
            (130, seated, Some(20), Some(20)),
        ]
    );
    assert_eq!(client.state_json()["rtt_ms"], json!(333));
    // Asked at 30, 70 and 110; the server's four requests were all answered.
    assert_eq!(
        client.state_json()["echoes"],
        json!({ "sent": 3, "measured": 3, "answered": 4 })
    );
    // The server counts the round trip in its own ticks, as it steps them.
    let state = server.state_json(130);
    assert_eq!(seat_json(&state, 1)["rtt_ms"], json!(333));
}

/// A client that asked for a round trip before it heard the server's clock asked in its host's
/// own ticks, which are not the server's (a window counts its joined ticks until then): that
/// request is forgotten when the clock comes, its answer measures nothing, and its next send
/// asks again. Measured all the same, the count crossed two clocks.
#[test]
fn a_client_asks_again_once_it_heard_the_servers_clock() {
    let document = World::new("m", 1);
    let mut server = NetServer::new(session_config(), ServerConfig::default(), &document).unwrap();
    let conn = ClientId(1);
    server.connect(conn).unwrap();
    let mut client = NetClient::new(hello("watcher", Role::Spectator), document.clone()).unwrap();
    let slow = Profile {
        latency_ticks: 7,
        ..Profile::default()
    };
    let mut up = Loopback::new(slow, 51);
    let mut down = Loopback::new(slow, 52);
    let none: BTreeMap<EntityId, Replica> = BTreeMap::new();
    // What came for the client with the server's clock before tick 35: a state packet is 1
    // and a session packet 3 on the wire. The welcome (5) goes at once: the client is seated
    // at 20 and asks at 26, before it heard the clock.
    let mut held = Vec::new();
    let mut sends = Vec::new();
    for now in 1..=120 {
        while let Some(frame) = up.receive(now) {
            server.receive(now, conn, &frame, &document).unwrap();
        }
        for (to, frame) in server.send(now, &document, &none) {
            assert_eq!(to, conn);
            down.send(now, frame).unwrap();
        }
        while let Some(frame) = down.receive(now) {
            if now < 35 && matches!(packet_type(&frame), Ok(1 | 3)) {
                held.push(frame);
            } else {
                client.receive(&frame).unwrap();
            }
        }
        if now == 35 {
            for frame in held.drain(..) {
                client.receive(&frame).unwrap();
            }
        }
        if now % 10 == 6 {
            let clock = client.clock().is_some();
            let before = client.rtt_ticks();
            for frame in client.send(now, None).unwrap() {
                up.send(now, frame).unwrap();
            }
            sends.push((now, client.state(), clock, before, client.rtt_ticks()));
        }
    }
    let seated = ClientState::Seated;
    assert_eq!(
        sends,
        vec![
            (6, ClientState::Connecting, false, None, None),
            (16, ClientState::Connecting, false, None, None),
            // Seated at 20, the server's clock not heard: it asks at 26.
            (26, seated, false, None, None),
            // The clock came at 35: the request of 26 is forgotten. The answer to it, back
            // at 40, measures nothing; the count of 36 minus 26 is not made.
            (36, seated, true, None, None),
            (46, seated, true, None, None),
            // Asked again at 36; back at 50; counted at the send of 56: twenty.
            (56, seated, true, None, Some(20)),
            (66, seated, true, Some(20), Some(20)),
            (76, seated, true, Some(20), Some(20)),
            (86, seated, true, Some(20), Some(20)),
            (96, seated, true, Some(20), Some(20)),
            (106, seated, true, Some(20), Some(20)),
            (116, seated, true, Some(20), Some(20)),
        ]
    );
    // Asked at 26, 36, 66 and 96; the last three came back and were measured.
    assert_eq!(
        client.state_json()["echoes"],
        json!({ "sent": 4, "measured": 3, "answered": 4 })
    );
}

/// A master takes a component off an instance while the world plays (`docs/design/journal.md`,
/// *Prefabs*, 2026-12-26): the server keeps it as `removed_components` (a later change of the
/// prefab does not bring it back), and the client's replica of that entity is the server's,
/// component left out; a client that joins afterwards gets the same document.
#[test]
fn a_component_a_master_took_off_an_instance_reaches_the_clients_and_a_late_joiner() {
    let (mut world, _, _) = world();
    world
        .put_prefab(gamecraft_world::Prefab {
            id: "totem".into(),
            name: "Totem".into(),
            components: vec![
                Component::Tags(Tags {
                    tags: vec!["totem".into()],
                }),
                Component::Health(Health::default()),
            ],
            children: Vec::new(),
        })
        .unwrap();
    let totem = world
        .spawn_prefab(
            "totem",
            gamecraft_world::Spawn {
                name: Some("Totem".into()),
                position: [66.0, 0.0, 66.0],
                ..gamecraft_world::Spawn::default()
            },
        )
        .unwrap()
        .id;
    let mut host = Host::new(world.clone());
    let mut peers = Vec::new();
    for (conn, (name, role)) in [("ana", Role::Player), ("gil", Role::GameMaster)]
        .into_iter()
        .enumerate()
    {
        let conn = conn as u32 + 1;
        host.net.connect(ClientId(conn)).unwrap();
        let client = NetClient::new(hello(name, role), world.clone()).unwrap();
        peers.push(peer(conn, client, clean(3), u64::from(conn)));
    }
    run(&mut host, &mut peers, 1..=20, |_, _, _| None);
    // Gil takes the totem's health off, as a master may, and the prefab gains a tag after it.
    // (The prefab gains a launcher, which an entity may carry on its own; a second `tags`
    // would be refused.)
    let mut changed = world.prefab("totem").unwrap().clone();
    changed
        .components
        .push(Component::Launcher(Launcher::default()));
    run(&mut host, &mut peers, 21..=40, |index, now, client| {
        if now != 30 {
            return None;
        }
        if index == 1 {
            client
                .request(
                    "entity.remove_component",
                    json!({"id": totem.0, "type": "health"}),
                )
                .unwrap();
        }
        None
    });
    let current = host.session.current_world();
    let kinds: Vec<&str> = current
        .entity(totem)
        .unwrap()
        .components
        .iter()
        .map(Component::kind)
        .collect();
    assert_eq!(kinds, ["tags"], "the master's command took the health off");
    assert_eq!(
        current.removed_components_of(totem),
        vec!["health".to_owned()]
    );
    assert!(
        peers[1].replies.iter().all(|(_, r)| r.is_ok()),
        "{:?}",
        peers[1].replies
    );
    // The prefab changes after it: the instance keeps the loss and takes what is new.
    host.session
        .run("prefab.set", &serde_json::to_value(&changed).unwrap())
        .unwrap();
    run(&mut host, &mut peers, 41..=80, |_, _, _| None);
    let current = host.session.current_world();
    let kinds: Vec<&str> = current
        .entity(totem)
        .unwrap()
        .components
        .iter()
        .map(Component::kind)
        .collect();
    assert_eq!(kinds, ["tags", "launcher"], "lost stays lost, new is taken");
    for peer in &peers {
        assert!(
            document_equal(&host, &peer.client),
            "a client's document is the server's"
        );
    }
    // A player who joins afterwards is handed the document as the server has it.
    let (ticks, _, _) = join_at(80, 0);
    assert!(ticks > 0, "the join took {ticks} ticks");
}

#[test]
fn a_check_whose_answer_is_on_its_way_is_waiting_and_one_whose_answer_is_lost_is_counted() {
    let (world, _, _) = world();
    let mut host = Host::new(world.clone());
    let config = SessionConfig {
        check_ticks: 30,
        ..session_config()
    };
    host.net = NetServer::new(config, replication_config(), host.session.document()).unwrap();
    let mut peers = two_players(&mut host, &world, 3);
    run(&mut host, &mut peers, 1..=29, |_, _, _| None);
    // The check of tick 30 goes out; its answer needs the link's three ticks twice: until it
    // comes the check waits, and the state says so.
    run(&mut host, &mut peers, 30..=35, |_, _, _| None);
    let state = host.net.state_json(35);
    let interest = &state["seats"][0]["interest"];
    eprintln!("WAITING: {interest}");
    assert_eq!(interest["checks_sent"], json!(1), "{interest}");
    assert_eq!(interest["matched"], json!(0), "{interest}");
    assert_eq!(interest["waiting"], json!(1), "{interest}");
    assert_eq!(interest["unanswered"], json!(0), "{interest}");
    run(&mut host, &mut peers, 36..=36, |_, _, _| None);
    let state = host.net.state_json(36);
    let interest = &state["seats"][0]["interest"];
    assert_eq!(interest["matched"], json!(1), "{interest}");
    assert_eq!(interest["waiting"], json!(0), "{interest}");
    run(&mut host, &mut peers, 37..=59, |_, _, _| None);
    // The check of tick 60 loses its answer: every frame the seat sends up from 60 to 65 is
    // lost, and the next check takes its place. Until 2026-12-27 nothing said so: it was in
    // no count, and the seat's interest was never compared again for it.
    let kept = std::mem::replace(
        &mut peers[0].up,
        Loopback::new(
            Profile {
                latency_ticks: 3,
                jitter_ticks: 0,
                loss_per_mille: 1000,
                duplicate_per_mille: 0,
            },
            7,
        ),
    );
    run(&mut host, &mut peers, 60..=65, |_, _, _| None);
    peers[0].up = kept;
    run(&mut host, &mut peers, 66..=100, |_, _, _| None);
    let state = host.net.state_json(100);
    let interest = &state["seats"][0]["interest"];
    eprintln!("LOST: {interest}");
    let sent = interest["checks_sent"].as_u64().unwrap();
    let matched = interest["matched"].as_u64().unwrap();
    let differed = interest["differed"].as_u64().unwrap();
    let waiting = interest["waiting"].as_u64().unwrap();
    let unanswered = interest["unanswered"].as_u64().unwrap();
    assert_eq!(
        unanswered, 1,
        "{interest}: the check of tick 60 lost its answer"
    );
    assert_eq!(
        sent,
        matched + differed + waiting + unanswered,
        "{interest}"
    );
}

#[test]
fn a_seat_that_returns_with_a_check_still_waiting_keeps_the_count_whole() {
    let (world, _, _) = world();
    let mut host = Host::new(world.clone());
    let config = SessionConfig {
        check_ticks: 30,
        timeout_ticks: 30,
        ..session_config()
    };
    host.net = NetServer::new(config, replication_config(), host.session.document()).unwrap();
    host.net.connect(ClientId(1)).unwrap();
    let mut peers = vec![peer(
        1,
        NetClient::new(hello("ana", Role::Player), world.clone()).unwrap(),
        clean(3),
        1,
    )];
    run(&mut host, &mut peers, 1..=30, |_, now, client| {
        (client.state() == ClientState::Seated).then(|| walk(0, now))
    });
    // The check of tick 30 is out; its answer needs six ticks. The player drops now.
    let token = peers[0].client.welcome().unwrap().token;
    let out = host.net.seat_stats(1).unwrap().checks_sent;
    assert_eq!(out, 1, "one check out");
    step_alone(&mut host, 31..=200);
    assert_eq!(host.absent, vec![1]);
    // It comes back by its token, on a new connection, and the session goes on past more checks.
    host.net.connect(ClientId(2)).unwrap();
    let returning = Hello {
        token,
        ..hello("ana", Role::Player)
    };
    let mut peers = vec![peer(
        2,
        NetClient::new(returning, world.clone()).unwrap(),
        clean(3),
        2,
    )];
    run(&mut host, &mut peers, 201..=300, |_, now, client| {
        (client.state() == ClientState::Seated).then(|| walk(0, now))
    });
    assert_eq!(peers[0].client.state(), ClientState::Seated);
    let state = host.net.state_json(300);
    let interest = &state["seats"][0]["interest"];
    eprintln!("RETURNED: {interest}");
    let sent = interest["checks_sent"].as_u64().unwrap();
    let matched = interest["matched"].as_u64().unwrap();
    let differed = interest["differed"].as_u64().unwrap();
    let waiting = interest["waiting"].as_u64().unwrap();
    let unanswered = interest["unanswered"].as_u64().unwrap();
    assert_eq!(
        sent,
        matched + differed + waiting + unanswered,
        "{interest}: a check that waited when the seat left is in a count"
    );
    assert!(unanswered >= 1, "{interest}");
}
