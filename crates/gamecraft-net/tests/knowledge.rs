//! What a player may read (`docs/design/networking.md`, *What a player may read*), over the
//! loopback with lossy links: a player seat's readings answer only of what its client holds
//! (its own characters, the moving entities that came near them, and what hangs on those),
//! while a spectator and a game master are answered from the whole world.
//!
//! Its oracles: a player cannot read a character two kilometres off and can read one fifty
//! metres off; `sim.state` lists only the characters it holds; a ray through a character it
//! does not hold met nothing, while the terrain and a solid are still measured; the game
//! master and the spectator see everything; the world is measured for a player as before
//! wherever nothing moves; hostile readings never stop the server.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use std::collections::{BTreeMap, BTreeSet};

use gamecraft_engine::Session;
use gamecraft_math::Rng;
use gamecraft_net::session::moving;
use gamecraft_net::{
    ClientId, ClientState, Event, Hello, Knowledge, Link, Loopback, NetClient, NetServer, Profile,
    Role, ServerConfig, SessionConfig, capture,
};
use gamecraft_world::{
    Body, Character, Component, EntityDraft, EntityId, Shape, ShapeKind, Terrain, TerrainSource,
    World,
};
use serde_json::{Map, Value, json};

const FINGERPRINT: u64 = 0x005e_ed0f_9a3e;
const ENGINE: &str = "test-engine";
/// Within this many metres of its characters a player holds a moving entity.
const ENTER_M: f64 = 50.0;

/// The entities of the world, by their part.
#[derive(Clone, Copy, Debug)]
struct Places {
    /// The character the first player is given: at the origin.
    first: EntityId,
    /// The character of the second player, `ENTER_M` short of its edge.
    second: EntityId,
    /// A character two kilometres east, which nobody plays.
    far: EntityId,
    /// A body five metres off, and the part that hangs on it.
    barrel: EntityId,
    lid: EntityId,
    /// A body beside the far character.
    far_barrel: EntityId,
    /// A solid beside the far character: it does not move, so everybody's.
    far_crate: EntityId,
    /// A solid a hundred metres north of the origin.
    wall: EntityId,
}

/// A flat world six kilometres wide: two characters within reach of each other, one two
/// kilometres off, bodies beside them, and solids that never move.
fn world() -> (World, Places) {
    let mut world = World::new("knowledge", 1);
    world.terrain = Some(Terrain {
        size_m: 6000.0,
        cell_m: 50.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    fn add(world: &mut World, name: &str, at: [f64; 3], components: Vec<Component>) -> EntityId {
        world
            .add_entity(EntityDraft {
                name: name.to_owned(),
                position: at,
                components,
                ..EntityDraft::default()
            })
            .unwrap()
    }
    let character = || vec![Component::Character(Character::default())];
    let solid = |size: [f64; 3]| {
        vec![Component::Shape(Shape {
            kind: ShapeKind::Box,
            size,
            ..Shape::default()
        })]
    };
    let body = || {
        let mut components = solid([1.0; 3]);
        components.push(Component::Body(Body::default()));
        components
    };
    let first = add(&mut world, "first", [0.0, 0.0, 0.0], character());
    let second = add(
        &mut world,
        "second",
        [0.0, 0.0, -ENTER_M + 10.0],
        character(),
    );
    let far = add(&mut world, "far", [2000.0, 0.0, 0.0], character());
    let barrel = add(&mut world, "barrel", [5.0, 0.0, 5.0], body());
    // A part that hangs on the barrel: it moves with it, so it is held with it.
    let lid = world
        .add_entity_under(
            EntityDraft {
                name: "lid".to_owned(),
                position: [5.0, 1.0, 5.0],
                ..EntityDraft::default()
            },
            barrel,
        )
        .unwrap();
    let far_barrel = add(&mut world, "far barrel", [2000.0, 0.0, 20.0], body());
    let far_crate = add(
        &mut world,
        "far crate",
        [2000.0, 0.0, 10.0],
        solid([1.0; 3]),
    );
    let wall = add(
        &mut world,
        "wall",
        [2.0, 0.5, 100.0],
        solid([2.0, 1.0, 2.0]),
    );
    (
        world,
        Places {
            first,
            second,
            far,
            barrel,
            lid,
            far_barrel,
            far_crate,
            wall,
        },
    )
}

fn hello(name: &str, role: Role) -> Hello {
    Hello {
        fingerprint: FINGERPRINT,
        engine: ENGINE.to_owned(),
        target: "native".to_owned(),
        name: name.to_owned(),
        role,
        token: 0,
    }
}

fn session_config() -> SessionConfig {
    SessionConfig {
        fingerprint: FINGERPRINT,
        engine: ENGINE.to_owned(),
        open_game_master: true,
        ..SessionConfig::default()
    }
}

fn replication_config() -> ServerConfig {
    ServerConfig {
        enter_m: ENTER_M,
        leave_m: ENTER_M + 10.0,
        ..ServerConfig::default()
    }
}

/// A client with its two links, the readings it sent, and their replies.
struct Peer {
    conn: ClientId,
    client: NetClient,
    down: Loopback,
    up: Loopback,
    /// What it asked: the number of the request, the command and its parameters.
    asked: Vec<(u64, String, Value)>,
    replies: Vec<(u64, Result<Value, String>)>,
}

impl Peer {
    /// Whether the server gave the client `entity` to play.
    fn plays(&self, entity: EntityId) -> bool {
        self.client
            .welcome()
            .is_some_and(|welcome| welcome.owned.contains(&entity))
    }

    /// Sends a reading to the server.
    fn ask(&mut self, method: &str, params: Value) {
        let id = self.client.request(method, params.clone()).unwrap();
        self.asked.push((id, method.to_owned(), params));
    }

    /// Sends a reading to the server when its queue has room for it; whether it does.
    fn ask_if_room(&mut self, method: &str, params: Value) -> bool {
        let Ok(id) = self.client.request(method, params.clone()) else {
            return false;
        };
        self.asked.push((id, method.to_owned(), params));
        true
    }

    /// The replies to every reading `method` was sent with exactly `params`, in the order they
    /// were asked for.
    fn answers(&self, method: &str, params: &Value) -> Vec<&Result<Value, String>> {
        let ids: Vec<u64> = self
            .asked
            .iter()
            .filter(|(_, asked, asked_params)| asked == method && asked_params == params)
            .map(|(id, _, _)| *id)
            .collect();
        self.replies
            .iter()
            .filter(|(id, _)| ids.contains(id))
            .map(|(_, reply)| reply)
            .collect()
    }

    /// The one reply to a reading, which succeeded: it must have arrived.
    fn ok(&self, method: &str, params: &Value) -> &Value {
        match self.answer(method, params) {
            Ok(reply) => reply,
            Err(sentence) => panic!("{method} {params} was refused: {sentence}"),
        }
    }

    /// The one reply to a reading, which was refused: its sentence.
    fn err(&self, method: &str, params: &Value) -> &String {
        match self.answer(method, params) {
            Ok(reply) => panic!("{method} {params} was answered: {reply}"),
            Err(sentence) => sentence,
        }
    }

    /// The one reply to a reading: it must have arrived.
    fn answer(&self, method: &str, params: &Value) -> &Result<Value, String> {
        let answers = self.answers(method, params);
        assert_eq!(answers.len(), 1, "{method} {params}: {answers:?}");
        answers[0]
    }
}

/// The server's host: the engine's session and the network session.
struct Host {
    session: Session,
    net: NetServer,
    /// The seats, by id: the role and the entities each plays.
    joined: BTreeMap<u32, (Role, Vec<EntityId>)>,
}

impl Host {
    fn new(world: World) -> Host {
        let mut session = Session::new(world.clone());
        session.run("sim.start", &json!({})).unwrap();
        let net =
            NetServer::new(session_config(), replication_config(), session.document()).unwrap();
        Host {
            session,
            net,
            joined: BTreeMap::new(),
        }
    }

    fn tick(&self) -> u64 {
        self.session.live().map(|sim| sim.tick()).unwrap()
    }

    /// The seat that plays `entity`.
    fn seat_of(&self, entity: EntityId) -> u32 {
        let seats: Vec<u32> = self
            .joined
            .iter()
            .filter(|(_, (_, owned))| owned.contains(&entity))
            .map(|(seat, _)| *seat)
            .collect();
        assert_eq!(seats.len(), 1, "{entity:?}: {seats:?}");
        seats[0]
    }

    /// Runs what the clients asked, then the inputs of tick `now`.
    fn handle(&mut self, now: u64) {
        for event in self.net.run_requests(now, &mut self.session) {
            match event {
                Event::Joined { seat, role, owned } => {
                    self.joined.insert(seat, (role, owned));
                }
                Event::Absent { seat, .. } | Event::Gone { seat, .. } => {
                    panic!("seat {seat} left at tick {now}: no client dropped")
                }
                Event::Request { .. } => unreachable!("run_requests runs the requests"),
            }
        }
        for (seat, entity, input) in self.net.take_inputs(now) {
            let mut params = input.clone();
            params.insert("entity".to_owned(), json!(entity.0));
            self.session
                .run("sim.input", &Value::Object(params))
                .unwrap();
            assert!(self.joined[&seat].1.contains(&entity));
        }
    }
}

/// Runs the server and `peers` for the ticks `ticks`; `act` gives each peer's readings and its
/// input per tick, once its packets of the tick arrived.
fn run(
    host: &mut Host,
    peers: &mut [Peer],
    ticks: std::ops::RangeInclusive<u64>,
    mut act: impl FnMut(usize, u64, &mut Peer),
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
        // The shots and the messages of the tick, as the server's host notes them.
        host.net.compensate(now, &mut host.session);
        host.net.note_shots(now, &host.session);
        host.net.note_messages(now, &host.session);
        host.net.note_owners(now, host.session.live().unwrap());
        let replicas = capture(host.session.live().unwrap());
        let frames = host.net.send(now, host.session.current_world(), &replicas);
        for (conn, frame) in frames {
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
            act(index, now, peer);
            for frame in peer.client.send(now, None).unwrap() {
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
        asked: Vec::new(),
        replies: Vec::new(),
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

/// The tick at which the readings of the first stretch are sent: everyone is seated.
const ASK_AT: u64 = 200;

/// The readings a player, the spectator and the game master send at `ASK_AT`.
fn first_readings(index: usize, peer: &mut Peer) {
    if index == 0 {
        for params in [
            json!({"id": "far"}),
            json!({"id": "far barrel"}),
            json!({"id": "far crate"}),
            json!({"id": "barrel"}),
            json!({"id": "lid"}),
            json!({"id": "second"}),
        ] {
            peer.ask("entity.get", params);
        }
        peer.ask("sim.state", json!({}));
        peer.ask("entity.find", json!({"component": "character"}));
        peer.ask("gm.overview", json!({}));
        peer.ask("world.inspect", json!({}));
        peer.ask("journal.get", json!({}));
        // East: through the far character. North: the wall. Down: the terrain.
        peer.ask(
            "query.raycast",
            json!({"origin": [2, 1, 0], "direction": [1, 0, 0], "max_m": 3000}),
        );
        peer.ask(
            "query.raycast",
            json!({"origin": [2, 0.5, 0], "direction": [0, 0, 1], "max_m": 300}),
        );
        peer.ask(
            "query.raycast",
            json!({"origin": [2, 1, 0], "direction": [0, -1, 0]}),
        );
    } else if index == 2 {
        peer.ask("entity.get", json!({"id": "far"}));
        peer.ask("sim.state", json!({}));
    } else if index == 3 {
        peer.ask("entity.get", json!({"id": "far"}));
        peer.ask("entity.find", json!({"component": "character"}));
        peer.ask(
            "query.raycast",
            json!({"origin": [2, 1, 0], "direction": [1, 0, 0], "max_m": 3000}),
        );
        peer.ask("gm.overview", json!({}));
        peer.ask("world.inspect", json!({}));
        peer.ask("journal.get", json!({}));
    }
}

/// The ids under `key` of the rows of `list`, in order.
fn ids(reply: &Value, list: &str, key: &str) -> Vec<u64> {
    reply[list]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row[key].as_u64().unwrap())
        .collect()
}

#[test]
fn a_player_is_answered_only_of_what_its_client_holds_and_a_master_of_everything() {
    let (world, places) = world();
    let mut host = Host::new(world.clone());
    let mut peers = Vec::new();
    for (conn, (name, role)) in [
        ("ana", Role::Player),
        ("ben", Role::Player),
        ("watcher", Role::Spectator),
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
    run(&mut host, &mut peers, 1..=ASK_AT, |_, _, _| {});
    for peer in &peers {
        assert_eq!(peer.client.state(), ClientState::Seated);
    }
    assert_eq!(host.joined.len(), 4);
    // Over lossy links either player may be seated first and given the character at the
    // origin: `peers[0]` is the one that plays it.
    if !peers[0].plays(places.first) {
        peers.swap(0, 1);
    }
    run(
        &mut host,
        &mut peers,
        ASK_AT + 1..=ASK_AT + 100,
        |index, now, peer| {
            if now == ASK_AT + 1 {
                first_readings(index, peer);
            }
        },
    );

    // Everyone is seated: the players with the two near characters, the others with none.
    assert_eq!(host.joined[&host.seat_of(places.first)].0, Role::Player);
    assert_eq!(host.joined[&host.seat_of(places.second)].0, Role::Player);
    assert!(
        peers
            .iter()
            .all(|peer| peer.client.state() == ClientState::Seated)
    );
    let ana = &peers[0];
    let watcher = &peers[2];
    let gm = &peers[3];
    assert!(ana.plays(places.first) && peers[1].plays(places.second));
    assert_eq!(ana.asked.len(), 14);
    assert_eq!(ana.replies.len(), 14, "{:?}", ana.replies);

    // The far character and the far body are refused, by name as by id, in a sentence that
    // names the command, the seat, the parameter and the way out.
    let seat = host.seat_of(places.first);
    for (params, entity) in [
        (json!({"id": "far"}), places.far),
        (json!({"id": "far barrel"}), places.far_barrel),
    ] {
        let sentence = ana.err("entity.get", &params);
        assert_eq!(
            sentence,
            &format!(
                "entity.get: refused for seat {seat}: `id` names entity {}, which is not known \
                 to this seat: a player is answered only of the moving entities its client \
                 holds (its own, and those that came within {ENTER_M} m of them); ask again \
                 when it is near, or ask a game master",
                entity.0
            )
        );
    }
    // What does not move, what hangs on what it holds, and the character near it: its.
    for name in ["far crate", "barrel", "lid", "second"] {
        let reply = ana.ok("entity.get", &json!({"id": name}));
        assert_eq!(reply["name"], json!(name), "{name}: {reply}");
    }
    // The same id, asked for with a number.
    let reply = ana.ok("entity.get", &json!({"id": "far crate"}));
    assert_eq!(reply["id"], json!(places.far_crate.0));

    // `sim.state`: only the characters it holds, and the far body is in no list.
    let state = ana.ok("sim.state", &json!({}));
    let characters = ids(state, "characters", "id");
    assert_eq!(characters, [places.first.0, places.second.0], "{state}");
    assert!(!mentions(state, places.far), "{state}");
    assert!(
        state["hash"].is_string(),
        "the state hash is still told: {state}"
    );
    // `entity.find`: the rows and the total.
    let found = ana.ok("entity.find", &json!({"component": "character"}));
    assert_eq!(
        ids(found, "entities", "id"),
        [places.first.0, places.second.0]
    );
    assert!(found.get("total").is_none(), "{found}");
    // `gm.overview` and `world.inspect`: the far character is not in them, the far crate is.
    let overview = ana.ok("gm.overview", &json!({}));
    assert_eq!(
        ids(overview, "characters", "id"),
        [places.first.0, places.second.0]
    );
    assert!(overview.get("teams").is_none(), "{overview}");
    let far_key = places.far.0.to_string();
    assert!(
        overview
            .get("names")
            .is_none_or(|names| names.get(&far_key).is_none()),
        "{overview}"
    );
    let inspect = ana.ok("world.inspect", &json!({}));
    let inspected: BTreeSet<u64> = ids(inspect, "entities", "id").into_iter().collect();
    assert!(inspected.contains(&places.far_crate.0), "{inspect}");
    assert!(!inspected.contains(&places.far.0), "{inspect}");
    assert!(!inspected.contains(&places.far_barrel.0), "{inspect}");
    assert!(inspect.get("entity_count").is_none(), "{inspect}");
    // The journal: a command of the game master's is not a player's to read again.
    // The journal: the commands in it are the host's and the game master's, not a player's to
    // read again.
    let journal = ana.ok("journal.get", &json!({}));
    assert_eq!(journal["entries"], json!([]), "{journal}");
    assert!(gm.ok("journal.get", &json!({}))["entries"].is_array());

    // The ray through the far character met nothing. The wall and the terrain are measured.
    let east = json!({"origin": [2, 1, 0], "direction": [1, 0, 0], "max_m": 3000});
    assert_eq!(*ana.ok("query.raycast", &east), json!({"hit": false}));
    let north = json!({"origin": [2, 0.5, 0], "direction": [0, 0, 1], "max_m": 300});
    let reply = ana.ok("query.raycast", &north);
    assert_eq!(reply["hit"], json!(true));
    assert_eq!(reply["entity"], json!(places.wall.0));
    assert!(
        (reply["distance_m"].as_f64().unwrap() - 99.0).abs() < 1.0e-6,
        "{reply}"
    );
    let down = json!({"origin": [2, 1, 0], "direction": [0, -1, 0]});
    let reply = ana.ok("query.raycast", &down);
    assert_eq!(reply["kind"], json!("terrain"));
    assert!(
        (reply["distance_m"].as_f64().unwrap() - 1.0).abs() < 1.0e-6,
        "{reply}"
    );

    // The spectator and the game master see everything, as before.
    for reader in [watcher, gm] {
        let reply = reader.ok("entity.get", &json!({"id": "far"}));
        assert_eq!(reply["name"], json!("far"));
    }
    let found = gm.ok("entity.find", &json!({"component": "character"}));
    assert_eq!(found["total"], json!(3));
    assert_eq!(
        ids(found, "entities", "id"),
        [places.first.0, places.second.0, places.far.0]
    );
    let reply = gm.ok(
        "query.raycast",
        &json!({"origin": [2, 1, 0], "direction": [1, 0, 0], "max_m": 3000}),
    );
    assert_eq!(reply["hit"], json!(true));
    assert_eq!(reply["entity"], json!(places.far.0));
    let overview = gm.ok("gm.overview", &json!({}));
    assert!(ids(overview, "characters", "id").contains(&places.far.0));
    assert!(overview.get("teams").is_some(), "{overview}");
    let inspect = gm.ok("world.inspect", &json!({}));
    assert!(inspect["entity_count"].as_u64().is_some());

    // What the server counted: the player's refusals and cut replies, nothing for the others.
    let stats = host.net.seat_stats(seat).unwrap();
    assert_eq!(stats.refused_unknown, 2);
    assert_eq!(stats.refused_requests, 0);
    assert!(stats.censored_replies >= 5, "{stats:?}");
    assert!(stats.hidden >= 5, "{stats:?}");
    let other = host.seat_of(places.second);
    let stats = host.net.seat_stats(other).unwrap();
    assert_eq!(
        (stats.refused_unknown, stats.censored_replies, stats.hidden),
        (0, 0, 0)
    );
    for (other, (role, _)) in &host.joined {
        if *role == Role::Player {
            continue;
        }
        let stats = host.net.seat_stats(*other).unwrap();
        assert_eq!(
            (stats.refused_unknown, stats.censored_replies, stats.hidden),
            (0, 0, 0)
        );
    }

    // The barrel and the part that hangs on it came near the first player: it holds both.
    assert!(ana.client.world().entity(places.barrel).is_some());
    assert!(ana.client.world().entity(places.lid).is_some());
    assert!(ana.client.world().entity(places.far).is_none());
    assert!(ana.client.world().entity(places.far_barrel).is_none());
    assert!(ana.client.world().entity(places.far_crate).is_some());
    // What each player is answered of is what its client holds: no reading can tell it of an
    // entity its document has no record of.
    let server_world = host.session.current_world();
    let movers = moving(server_world);
    for peer in peers.iter().take(2) {
        let relevant = host.net.replication().relevant(peer.conn).unwrap();
        let owned: Vec<EntityId> = host
            .joined
            .values()
            .flat_map(|(_, owned)| owned.iter().copied())
            .filter(|id| peer.client.welcome().unwrap().owned.contains(id))
            .collect();
        let known = Knowledge::of_world(server_world, &relevant, &owned, ENTER_M);
        for entity in peer.client.world().entities() {
            if movers.contains(&entity.id) {
                assert!(
                    known.unknown().all(|id| id != entity.id),
                    "peer {} holds {} while not knowing it",
                    peer.conn.0,
                    entity.id.0
                );
            }
        }
    }

    // The game master brings the far character to the first player: it is answered of from
    // then, by the same reading that was refused.
    run(
        &mut host,
        &mut peers,
        ASK_AT + 101..=ASK_AT + 160,
        |index, now, peer| {
            if index == 3 && now == ASK_AT + 101 {
                peer.ask(
                    "entity.set",
                    json!({"id": "far", "position": [ENTER_M - 10.0, 0, 0]}),
                );
            }
        },
    );
    assert!(
        peers[3]
            .answer(
                "entity.set",
                &json!({"id": "far", "position": [ENTER_M - 10.0, 0, 0]})
            )
            .is_ok()
    );
    run(
        &mut host,
        &mut peers,
        ASK_AT + 161..=ASK_AT + 260,
        |index, now, peer| {
            if index == 0 && now == ASK_AT + 201 {
                peer.ask("entity.get", json!({"id": "far"}));
                peer.ask("sim.state", json!({}));
                peer.ask(
                    "query.raycast",
                    json!({"origin": [2, 1, 0], "direction": [1, 0, 0], "max_m": 3000}),
                );
            }
        },
    );
    let replies = peers[0].answers("entity.get", &json!({"id": "far"}));
    assert_eq!(replies.len(), 2, "{:?}", peers[0].replies);
    let reply = replies[1].as_ref().unwrap();
    assert_eq!(reply["position"][0], json!(ENTER_M - 10.0));
    let states = peers[0].answers("sim.state", &json!({}));
    let characters = ids(states[1].as_ref().unwrap(), "characters", "id");
    assert_eq!(characters, [places.first.0, places.second.0, places.far.0]);
    let rays = peers[0].answers(
        "query.raycast",
        &json!({"origin": [2, 1, 0], "direction": [1, 0, 0], "max_m": 3000}),
    );
    assert_eq!(rays[1].as_ref().unwrap()["entity"], json!(places.far.0));
    let stats = host.net.seat_stats(seat).unwrap();
    assert_eq!(stats.refused_unknown, 2);

    // And takes it away again: the player's client is told so in an edit.
    run(
        &mut host,
        &mut peers,
        ASK_AT + 261..=ASK_AT + 320,
        |index, now, peer| {
            if index == 3 && now == ASK_AT + 261 {
                peer.ask("entity.set", json!({"id": "far", "position": [2000, 0, 0]}));
            }
        },
    );
    run(
        &mut host,
        &mut peers,
        ASK_AT + 321..=ASK_AT + 420,
        |index, now, peer| {
            if index == 0 && now == ASK_AT + 361 {
                peer.ask("entity.get", json!({"id": "far"}));
            }
        },
    );
    let replies = peers[0].answers("entity.get", &json!({"id": "far"}));
    assert_eq!(replies.len(), 3, "{:?}", peers[0].replies);
    let sentence = replies[2].as_ref().unwrap_err();
    assert!(sentence.starts_with(&format!(
        "entity.get: refused for seat {seat}: `id` names entity {}",
        places.far.0
    )));
    assert!(
        !peer_client_holds(&peers[0], places.far),
        "relevant {:?}, stats {:?}",
        host.net.replication().relevant(peers[0].conn),
        host.net.seat_stats(seat)
    );
    let stats = host.net.seat_stats(seat).unwrap();
    assert_eq!(stats.refused_unknown, 3);

    // The simulation ran on throughout, and every client is still with it.
    assert_eq!(host.tick(), ASK_AT + 420);
    for peer in &peers {
        assert_eq!(peer.client.state(), ClientState::Seated);
    }
}

/// Values no parameter of a reading makes sense of, as the engine's own `panic_hunt` sends
/// them: among them the id and the name of the character the seat does not hold.
fn hostile_values(far: EntityId) -> Vec<Value> {
    let long = "x".repeat(2000);
    let mut nested = json!(0);
    for _ in 0..100 {
        nested = json!([nested]);
    }
    vec![
        json!(null),
        json!(true),
        json!(false),
        json!(0),
        json!(-1),
        json!(0.5),
        json!(1e-300),
        json!(1e300),
        json!(-1e300),
        json!(f64::MAX),
        json!(u64::MAX),
        json!(i64::MIN),
        json!(4_294_967_296u64),
        json!(""),
        json!("NaN"),
        json!("inf"),
        json!("1"),
        json!("Scout"),
        json!(long),
        json!([]),
        json!([0, 0]),
        json!([0, 0, 0]),
        json!([1e300, -1e300]),
        json!([1e300, 1e300, 1e300]),
        json!(["a", "b", "c"]),
        json!([1, 2, 3, 4]),
        Value::Array(vec![json!(0); 2000]),
        nested,
        json!({}),
        json!({"type": "shape"}),
        json!([{"id": far}, {"id": far}]),
        json!([far.0, far.0]),
        // The character the seat does not hold, by id and by name: refused, never a panic.
        json!(far.0),
        json!("far"),
        json!({"id": far.0}),
    ]
}

/// Prints what a seat asked last when the test panics: the panic names the tick, this names
/// the reading.
struct LastAsked(Vec<(String, Value)>);

impl Drop for LastAsked {
    fn drop(&mut self) {
        if std::thread::panicking() {
            for (method, params) in &self.0 {
                eprintln!("asked last: {method} {}", truncate(params));
            }
        }
    }
}

fn truncate(params: &Value) -> String {
    let mut text = params.to_string();
    text.truncate(200);
    text
}

#[test]
fn a_character_the_master_adds_far_off_is_not_answered_of_before_it_comes_near() {
    let (world, places) = world();
    let mut host = Host::new(world.clone());
    let mut peers = Vec::new();
    for (conn, (name, role)) in [
        ("ana", Role::Player),
        ("gm", Role::GameMaster),
        ("ben", Role::Player),
    ]
    .into_iter()
    .enumerate()
    {
        let conn = conn as u32 + 1;
        host.net.connect(ClientId(conn)).unwrap();
        let client = NetClient::new(hello(name, role), world.clone()).unwrap();
        peers.push(peer(conn, client, Profile::default(), u64::from(conn) * 7));
    }
    run(&mut host, &mut peers, 1..=100, |_, _, _| {});
    for peer in &peers {
        assert_eq!(peer.client.state(), ClientState::Seated);
    }
    // Over a link without delay the readings of a tick reach the server in one batch, in
    // seat order: the first player's list, the master's `entity.add`, the other player's list.
    let added = json!({
        "name": "newcomer",
        "position": [2000, 0, 30],
        "components": [{"type": "character"}]
    });
    let list = json!({"component": "character"});
    run(
        &mut host,
        &mut peers,
        101..=101,
        |index, _, peer| match index {
            0 => peer.ask("entity.find", list.clone()),
            1 => peer.ask("entity.add", added.clone()),
            2 => peer.ask("entity.find", list.clone()),
            _ => unreachable!(),
        },
    );
    run(&mut host, &mut peers, 102..=160, |_, _, _| {});
    let newcomer = EntityId(peers[1].ok("entity.add", &added)["id"].as_u64().unwrap());
    assert_ne!(newcomer, places.far);
    // Neither player's list, in the batch the character was added in, has it.
    for player in [&peers[0], &peers[2]] {
        let found = player.ok("entity.find", &list);
        assert_eq!(
            ids(found, "entities", "id"),
            [places.first.0, places.second.0],
            "{found}"
        );
        assert!(!player.client.world().entity(newcomer).is_some());
    }
    // The master brings it within reach of both players: then they are answered of it.
    let near = json!({"id": newcomer.0, "position": [30, 0, -20]});
    run(&mut host, &mut peers, 161..=161, |index, _, peer| {
        if index == 1 {
            peer.ask("entity.set", near.clone());
        }
    });
    run(&mut host, &mut peers, 162..=260, |_, _, _| {});
    assert!(peers[1].answer("entity.set", &near).is_ok());
    run(&mut host, &mut peers, 261..=261, |index, _, peer| {
        if index != 1 {
            peer.ask("entity.find", list.clone());
            peer.ask("entity.get", json!({"id": "newcomer"}));
        }
    });
    run(&mut host, &mut peers, 262..=300, |_, _, _| {});
    for player in [&peers[0], &peers[2]] {
        let found = player.answers("entity.find", &list);
        let listed = ids(found[1].as_ref().unwrap(), "entities", "id");
        assert!(listed.contains(&newcomer.0), "{listed:?}");
        assert_eq!(
            player.ok("entity.get", &json!({"id": "newcomer"}))["name"],
            json!("newcomer")
        );
    }
}

/// A flat world of 256 metres, as `session.rs` plays it: two characters ten metres apart, one
/// far away, and a crate. The hunt sends thousands of readings: a small world keeps each
/// cheap, and every reading still has a moving entity the seat does not hold.
fn small_world() -> (World, EntityId) {
    let mut world = World::new("knowledge", 2);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let mut add = |name: &str, at: [f64; 3]| {
        world
            .add_entity(EntityDraft {
                name: name.to_owned(),
                position: at,
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .unwrap()
    };
    add("first", [60.0, 0.0, 60.0]);
    add("second", [70.0, 0.0, 60.0]);
    let far = add("far", [200.0, 0.0, 200.0]);
    (world, far)
}

#[test]
fn no_reading_a_player_may_send_panics_on_hostile_parameters() {
    let (world, far) = small_world();
    let mut host = Host::new(world.clone());
    let mut peers = Vec::new();
    for (conn, name) in ["ana", "ben"].into_iter().enumerate() {
        let conn = conn as u32 + 1;
        host.net.connect(ClientId(conn)).unwrap();
        let client = NetClient::new(hello(name, Role::Player), world.clone()).unwrap();
        peers.push(peer(conn, client, Profile::default(), u64::from(conn) * 7));
    }
    run(&mut host, &mut peers, 1..=60, |_, _, _| {});
    for peer in &peers {
        assert_eq!(peer.client.state(), ClientState::Seated);
    }
    // The players were given the two near characters: nobody plays the far one, so neither
    // player holds it.
    assert!(peers.iter().all(|peer| !peer.plays(far)));

    // Every reading a player may send (so one added later is hunted by itself): its example,
    // each of its parameters alone with a hostile value and in place in the example, and
    // parameters that are no object.
    let mut hunt: Vec<(String, Value)> = Vec::new();
    let values = hostile_values(far);
    let specs: Vec<_> = host.session.specs().into_iter().cloned().collect();
    let mut readings = 0;
    for spec in &specs {
        if spec.right() != gamecraft_engine::Right::Anyone {
            continue;
        }
        readings += 1;
        let example = spec.example.as_object().cloned().unwrap_or_default();
        let mut push = |params: Value| hunt.push((spec.name.clone(), params));
        for not_an_object in [
            json!(1),
            json!("x"),
            json!([]),
            json!(true),
            json!([{}]),
            json!(null),
        ] {
            push(not_an_object);
        }
        push(Value::Object(example.clone()));
        let mut extra = example.clone();
        extra.insert("zzz_extra".to_owned(), json!(1));
        push(Value::Object(extra));
        for param in &spec.params {
            let mut missing = example.clone();
            missing.remove(&param.name);
            push(Value::Object(missing));
            for value in &values {
                let mut with = example.clone();
                with.insert(param.name.clone(), value.clone());
                push(Value::Object(with));
                let mut alone = Map::new();
                alone.insert(param.name.clone(), value.clone());
                push(Value::Object(alone));
            }
        }
    }
    assert!(readings >= 20, "{readings} readings");
    let total = hunt.len();
    assert!(total > 1000, "{total} hostile readings");

    // Two readings leave the client a tick: about what the replies' channel carries back, so
    // nothing piles up; when its queue is full the hunt waits.
    let mut last = LastAsked(Vec::new());
    let mut tick = 61;
    while !hunt.is_empty() {
        let rest = hunt.len();
        run(
            &mut host,
            &mut peers,
            tick..=tick + 199,
            |index, _, peer| {
                if index != 0 {
                    return;
                }
                for _ in 0..2 {
                    let Some((method, params)) = hunt.last().cloned() else {
                        return;
                    };
                    if !peer.ask_if_room(&method, params.clone()) {
                        return;
                    }
                    hunt.pop();
                    last.0.push((method, params));
                    if last.0.len() > 12 {
                        last.0.remove(0);
                    }
                }
            },
        );
        tick += 200;
        assert!(
            hunt.len() < rest,
            "the seat's readings stopped being sent at tick {tick}"
        );
    }
    // A quiet stretch for as long as replies are still on their way.
    let limit = tick + 20_000;
    while peers[0].replies.len() < total {
        assert!(
            tick < limit,
            "{} of {total} replies at tick {tick}; the first not answered: {:?}",
            peers[0].replies.len(),
            peers[0]
                .asked
                .iter()
                .find(|(id, _, _)| !peers[0].replies.iter().any(|(done, _)| done == id))
                .map(|(_, method, params)| (method, truncate(params)))
        );
        run(&mut host, &mut peers, tick..=tick + 199, |_, _, _| {});
        tick += 200;
    }
    drop(last);

    let ana = &peers[0];
    // Every reading got its one reply: an answer or a sentence.
    let asked: BTreeSet<u64> = ana.asked.iter().map(|(id, _, _)| *id).collect();
    let answered: BTreeSet<u64> = ana.replies.iter().map(|(id, _)| *id).collect();
    assert_eq!(asked.len(), total);
    assert_eq!(answered, asked);
    assert_eq!(ana.replies.len(), total);
    let refused = ana
        .replies
        .iter()
        .filter(|(_, reply)| reply.is_err())
        .count();
    assert!(refused > total / 2, "{refused} of {total} refused");
    // No answer tells of the far character.
    for (_, reply) in &ana.replies {
        if let Ok(reply) = reply {
            assert!(!mentions(reply, far), "{reply}");
        }
    }
    // The server went on, and every client is still with it.
    for peer in &peers {
        assert_eq!(peer.client.state(), ClientState::Seated);
    }
    // A reading whose reply is too big for the channel (a flight table of a hundred thousand
    // rows) is answered with a sentence that says so, never left unanswered.
    let oversized: Vec<&String> = ana
        .replies
        .iter()
        .filter_map(|(_, reply)| reply.as_ref().err())
        .filter(|sentence| sentence.contains("cannot be sent over this connection"))
        .collect();
    assert!(!oversized.is_empty(), "no reply was too big: {oversized:?}");
    assert!(
        oversized
            .iter()
            .all(|s| s.starts_with("query.flight_table:")),
        "{oversized:?}"
    );

    // The asking seat's refusals and cut replies are counted; the other player's are not.
    let asking = host
        .net
        .seat_stats(host.seat_of(owned_by(&peers[0])))
        .unwrap();
    assert!(asking.refused_unknown > 0, "{asking:?}");
    assert!(asking.censored_replies > 0, "{asking:?}");
    assert_eq!(
        asking.oversized_replies as usize,
        oversized.len(),
        "{asking:?}"
    );
    let quiet = host
        .net
        .seat_stats(host.seat_of(owned_by(&peers[1])))
        .unwrap();
    assert_eq!((quiet.refused_unknown, quiet.censored_replies), (0, 0));
}

/// The one character a client was given.
fn owned_by(peer: &Peer) -> EntityId {
    let owned = &peer.client.welcome().unwrap().owned;
    assert_eq!(owned.len(), 1);
    owned[0]
}

/// Whether a client's document holds a record of `entity`.
fn peer_client_holds(peer: &Peer, entity: EntityId) -> bool {
    peer.client.world().entity(entity).is_some()
}

#[test]
fn hostile_readings_from_a_player_are_answered_and_never_stop_the_server() {
    let (world, places) = world();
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
    let far = places.far.0;
    let methods: [&str; 12] = [
        "entity.get",
        "entity.find",
        "sim.state",
        "world.inspect",
        "gm.overview",
        "journal.get",
        "query.raycast",
        "query.line_of_sight",
        "nav.path",
        "query.aim",
        "query.cover",
        "entity.nope",
    ];
    let values = [
        json!(far),
        json!(-1),
        json!(1.5),
        json!(far as f64),
        json!(1.0e300),
        json!(u64::MAX),
        json!("far"),
        json!(""),
        json!([far, 0, 0]),
        json!({"id": far}),
        json!(null),
        json!(true),
        json!([far, far]),
    ];
    // What a hostile client sends: real readings with parameters that are no ids, ids of
    // entities it does not hold, points and junk, and a command that does not exist.
    // One reading every fourth tick: a reply of several hundred bytes has the time to come
    // back over a channel of 1200 bytes a tick.
    let mut rng = Rng::new(9);
    let mut sent = 0;
    run(&mut host, &mut peers, 1..=400, |_, now, peer| {
        if now % 4 != 0 || peer.client.state() != ClientState::Seated || !peer.plays(places.first) {
            return;
        }
        let method = methods[rng.below(methods.len() as u64) as usize];
        let mut params = Map::new();
        for key in [
            "id",
            "entity",
            "from",
            "to",
            "origin",
            "direction",
            "target",
            "x",
        ] {
            if rng.below(3) == 0 {
                params.insert(
                    key.to_owned(),
                    values[rng.below(values.len() as u64) as usize].clone(),
                );
            }
        }
        peer.ask(method, Value::Object(params));
        sent += 1;
    });
    assert!(sent >= 80, "{sent} hostile readings sent");
    // A quiet stretch in which the replies still on their way arrive.
    run(&mut host, &mut peers, 401..=520, |_, _, _| {});
    let ana = peers.iter().find(|peer| peer.plays(places.first)).unwrap();
    // Every reading got its one reply: an answer or a sentence, never silence.
    let asked: BTreeSet<u64> = ana.asked.iter().map(|(id, _, _)| *id).collect();
    let answered: BTreeSet<u64> = ana.replies.iter().map(|(id, _)| *id).collect();
    assert_eq!(asked.len(), sent);
    assert_eq!(
        answered,
        asked,
        "{} sent, {} answered",
        asked.len(),
        answered.len()
    );
    assert_eq!(ana.replies.len(), sent);
    for (_, reply) in &ana.replies {
        if let Err(sentence) = reply {
            assert!(!sentence.is_empty());
        }
    }
    // None of the answers is a row of the far character, or refers to it.
    for (id, reply) in &ana.replies {
        if let Ok(reply) = reply {
            let (method, params) = ana
                .asked
                .iter()
                .find(|(asked, _, _)| asked == id)
                .map(|(_, method, params)| (method.as_str(), params))
                .unwrap();
            assert!(!mentions(reply, places.far), "{method} {params}: {reply}");
        }
    }
    // The server went on: the other seats are seated, the simulation stepped, and what the
    // first player was refused is counted.
    assert_eq!(host.tick(), 520);
    for peer in &peers {
        assert_eq!(peer.client.state(), ClientState::Seated);
    }
    let stats = host.net.seat_stats(host.seat_of(places.first)).unwrap();
    assert!(
        stats.refused_unknown + stats.censored_replies > 0,
        "{stats:?}"
    );
    let stats = host.net.seat_stats(host.seat_of(places.second)).unwrap();
    assert_eq!((stats.refused_unknown, stats.censored_replies), (0, 0));
}

/// Whether `reply` has a row of the entity `far`, or a reference to it: an object named
/// after it, or a field that refers to an entity holding its id.
fn mentions(reply: &Value, far: EntityId) -> bool {
    fn id_is(value: &Value, far: EntityId) -> bool {
        value.as_u64() == Some(far.0)
    }
    fn walk(value: &Value, far: EntityId, name: &str) -> bool {
        match value {
            Value::Array(items) => items.iter().any(|item| walk(item, far, name)),
            Value::Object(fields) => {
                // A row of it: named after it, with its id or a place in the world (a
                // variable or a layer may be called the same).
                if fields.get("name").is_some_and(|n| n == name)
                    && (fields.get("id").is_some_and(|v| id_is(v, far))
                        || fields.contains_key("position"))
                {
                    return true;
                }
                if fields
                    .get("names")
                    .and_then(Value::as_object)
                    .is_some_and(|names| names.contains_key(&far.0.to_string()))
                {
                    return true;
                }
                fields.iter().any(|(key, value)| {
                    let reference = matches!(
                        key.as_str(),
                        "entity"
                            | "who"
                            | "item"
                            | "target"
                            | "parent"
                            | "source"
                            | "shooter"
                            | "by"
                            | "attacker"
                            | "vehicle"
                            | "sees"
                            | "children"
                    );
                    match value {
                        Value::Array(_) if reference => {
                            value.as_array().unwrap().iter().any(|v| id_is(v, far))
                        }
                        _ => (reference && id_is(value, far)) || walk(value, far, name),
                    }
                })
            }
            _ => false,
        }
    }
    walk(reply, far, "far")
}
