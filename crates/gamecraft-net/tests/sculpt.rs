//! Sculpted ground over the server's session (`docs/design/networking.md`, *As built:
//! sculpted ground*): what `terrain.sculpt`, `terrain.paint` and `terrain.remove_edit` change
//! of a served world reaches the clients as the strokes the document keeps, so that a
//! client's ground is the server's where it stands and where it does not, a client that joins
//! after the sculpt starts on it, and a player on the new ground predicts its own state to
//! the bit again.
//!
//! The oracles, counted and never timed:
//!
//! - after a sculpt on the server every client's terrain is the server's, and
//!   `query.ground_height` answers the same on a client as on the server, over the bump and
//!   beside it;
//! - a player whose character stands on the bump is corrected while the stroke is under way
//!   and never after: every tick it predicts from then on is the server's state to the bit;
//! - a client that joins after the sculpt holds it from its join edit alone, and a client
//!   whose cells do not hold the bump holds it too: the terrain is whole and a stroke is
//!   small;
//! - strokes added in one tick, removed, taken back by the editor's undo, and the layers a
//!   paint names, reach the clients as they are made, and a terrain cleared is gone.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unreachable,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use std::collections::BTreeMap;

use gamecraft_engine::Session;
use gamecraft_net::{
    ClientId, ClientState, Event, Exact, Hello, Link, Loopback, NetClient, NetServer, Pose,
    Predictor, Profile, Replica, Role, ServerConfig, SessionConfig, capture, exact_states,
    total_journal,
};
use gamecraft_project::streaming::StreamingSettings;
use gamecraft_world::{Character, Component, EntityDraft, EntityId, Terrain, TerrainSource, World};
use serde_json::{Map, Value, json};

const FINGERPRINT: u64 = 0x5c01_5c01_0000_0001;
const ENGINE: &str = "test-engine";
/// The cells' side, and the streamer's radius and band round a view.
const CELL_M: f64 = 16.0;
const RADIUS_M: f64 = 16.0;
const BAND_M: f64 = 4.0;
/// The relevancy of the replication: within the radius, and within radius and band, so a
/// seat is never shown what stands beyond its cells.
const ENTER_M: f64 = 12.0;
const LEAVE_M: f64 = 16.0;
/// The links: three ticks and up to two more, two frames in a hundred lost and one in a
/// hundred twice.
const PROFILE: Profile = Profile {
    latency_ticks: 3,
    jitter_ticks: 2,
    loss_per_mille: 20,
    duplicate_per_mille: 10,
};
/// How far ahead of its frame a player stamps its input.
const LEAD: u64 = 7;
/// One round trip over the links at the most, and a frame or two: within it what the server
/// did at a tick reached a client, and the client's answer the server.
const ROUND_TRIP: u64 = 2 * (PROFILE.latency_ticks as u64 + PROFILE.jitter_ticks as u64) + 4;
/// What a quiet stretch lasts in the tests that read a client's document after an edit: a
/// round trip, and a unit of the reliable channel that a link lost sent again and arrived.
const SETTLE: u64 = 4 * ROUND_TRIP;
/// The tick the server sculpts: its players sat down and the first predicts.
const SCULPT: u64 = 240;
/// The tick the last client joins, after the strokes and the removal.
const JOIN_AT: u64 = SCULPT + 121;
const END: u64 = SCULPT + 360;
/// The most bytes the strokes of one edit may take to a client: three strokes, each a line.
const EDIT_BYTES_MAX: u64 = 1024;

fn settings() -> StreamingSettings {
    StreamingSettings {
        radius_m: RADIUS_M,
        band_m: BAND_M,
        cell_m: CELL_M,
        ..StreamingSettings::default()
    }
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

/// A flat field of 128 m at cells of a metre, with three characters on foot: `on`, where the
/// bump is raised; `far`, sixty metres off, whose cells hold nothing of it; and `late`, for a
/// client that joins after the sculpt. In that order, so that the seats claim them so.
fn field() -> (World, [EntityId; 3]) {
    let mut world = World::new("sculpt", 7);
    world.terrain = Some(Terrain {
        size_m: 128.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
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
    let ids = [
        add("on", [0.0, 0.0, 0.0]),
        add("far", [60.0, 0.0, 60.0]),
        add("late", [-6.0, 0.0, 8.0]),
    ];
    world.validate().unwrap();
    (world, ids)
}

/// The height of the ground of `world` at `x`, `z`, as a session over it answers.
fn ground(world: &World, x: f64, z: f64) -> f64 {
    let mut session = Session::new(world.clone());
    let answer = session
        .run("query.ground_height", &json!({"x": x, "z": z}))
        .unwrap();
    answer["height_m"].as_f64().unwrap()
}

/// `query.ground_height` over the bump, on its slope, beside it, over the strokes far off
/// and where the late character stands.
fn readings(world: &World) -> Vec<Value> {
    let mut session = Session::new(world.clone());
    [
        (0.0, 0.0),
        (1.0, 0.0),
        (0.0, 2.0),
        (2.5, -1.0),
        (4.0, 0.0),
        (30.0, 30.0),
        (40.0, 40.0),
        (-6.0, 8.0),
    ]
    .into_iter()
    .map(|(x, z)| {
        session
            .run("query.ground_height", &json!({"x": x, "z": z}))
            .unwrap()
    })
    .collect()
}

/// A client with its two links.
struct Peer {
    conn: ClientId,
    client: NetClient,
    down: Loopback,
    up: Loopback,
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
    /// The record its next frame carries: the parameters of `sim.input`, without the entity.
    next_input: Option<Map<String, Value>>,
}

/// The server's host: the engine's session and the network session.
struct Host {
    session: Session,
    net: NetServer,
    /// The seats, by id: the role and the entities each plays.
    joined: BTreeMap<u32, (Role, Vec<EntityId>)>,
    /// The server's exact states of the characters seats play, by tick.
    exact: BTreeMap<u64, BTreeMap<EntityId, Exact>>,
    /// Whether the world plays; else the document is only edited.
    playing: bool,
    /// Whether the world steps on its input (`view.turn_based`): a frame without a move
    /// steps nothing.
    turn_based: bool,
}

/// The server, its clients, and the tick they are at.
struct Lab {
    host: Host,
    peers: Vec<Peer>,
    next_conn: u32,
    now: u64,
}

impl Lab {
    fn new(world: &World, playing: bool) -> Lab {
        let mut session = Session::new(world.clone());
        if playing {
            session.run("sim.start", &json!({})).unwrap();
        }
        let config = SessionConfig {
            fingerprint: FINGERPRINT,
            engine: ENGINE.to_owned(),
            open_game_master: true,
            ..SessionConfig::default()
        };
        let replication = ServerConfig {
            enter_m: ENTER_M,
            leave_m: LEAVE_M,
            ..ServerConfig::default()
        };
        let net = NetServer::new(config, replication, session.document())
            .unwrap()
            .with_residency(settings())
            .unwrap();
        Lab {
            host: Host {
                session,
                net,
                joined: BTreeMap::new(),
                exact: BTreeMap::new(),
                playing,
                turn_based: false,
            },
            peers: Vec::new(),
            next_conn: 1,
            now: 0,
        }
    }

    /// Connects a client that opened the document `world`; its index among the peers.
    fn connect(&mut self, world: &World, name: &str, role: Role, predict: bool) -> usize {
        let conn = self.next_conn;
        self.next_conn += 1;
        self.host.net.connect(ClientId(conn)).unwrap();
        let client = NetClient::new(hello(name, role), world.clone()).unwrap();
        let seed = u64::from(conn) * 7919;
        self.peers.push(Peer {
            conn: ClientId(conn),
            client,
            down: Loopback::new(PROFILE, seed),
            up: Loopback::new(PROFILE, seed + 100),
            predict,
            predictor: None,
            version: 0,
            last_exact: None,
            predicted: Vec::new(),
            corrections: Vec::new(),
            next_input: None,
        });
        self.peers.len() - 1
    }

    /// A command of the host's own on the server's session, between two ticks: as a line of
    /// the control protocol gives it, and what it changed goes out now, in journal order
    /// (`Serving::host_command`).
    fn host_command(&mut self, method: &str, params: Value) -> Value {
        let result = self
            .host
            .session
            .run(method, &params)
            .unwrap_or_else(|e| panic!("{method} at tick {}: {e}", self.now));
        self.host_changed();
        result
    }

    /// The host's document changed between two ticks: the seats follow it.
    fn host_changed(&mut self) {
        let session = &mut self.host.session;
        let journal = total_journal(session);
        let _ = self
            .host
            .net
            .sync_document(self.now, session.current_world(), None, journal);
    }

    /// One tick, as `Serving` runs it.
    fn tick(&mut self, now: u64) {
        self.now = now;
        for peer in self.peers.iter_mut() {
            while let Some(frame) = peer.up.receive(now) {
                self.host
                    .net
                    .receive(now, peer.conn, &frame, self.host.session.current_world())
                    .unwrap();
            }
        }
        self.handle(now);
        if self.host.playing {
            self.host
                .session
                .run("sim.step", &json!({"ticks": 1}))
                .unwrap();
            if !self.host.turn_based {
                assert_eq!(self.host.session.live().map(|sim| sim.tick()), Some(now));
            }
            self.host.net.compensate(now, &mut self.host.session);
            self.host.net.note_shots(now, &self.host.session);
            self.host.net.note_messages(now, &self.host.session);
            self.host
                .net
                .note_owners(now, self.host.session.live().unwrap());
            let owned: Vec<EntityId> = self
                .host
                .joined
                .values()
                .flat_map(|(_, owned)| owned.iter().copied())
                .collect();
            let exact = exact_states(self.host.session.live().unwrap(), &owned);
            self.host.exact.insert(now, exact);
        }
        let replicas: BTreeMap<EntityId, Replica> = if self.host.playing {
            capture(self.host.session.live().unwrap())
        } else {
            BTreeMap::new()
        };
        let frames = self
            .host
            .net
            .send(now, self.host.session.current_world(), &replicas);
        for (conn, frame) in frames {
            if let Some(peer) = self.peers.iter_mut().find(|peer| peer.conn == conn) {
                peer.down.send(now, frame).unwrap();
            }
        }
        for peer in self.peers.iter_mut() {
            while let Some(frame) = peer.down.receive(now) {
                peer.client.receive(&frame).unwrap();
            }
            predict(peer, now, now + LEAD);
            let input = peer.next_input.take();
            let input = input.as_ref().map(|input| (now + LEAD, input));
            for frame in peer.client.send(now, input).unwrap() {
                peer.up.send(now, frame).unwrap();
            }
        }
    }

    /// Runs what the clients asked, then the inputs of tick `now`.
    fn handle(&mut self, now: u64) {
        for event in self.host.net.run_requests(now, &mut self.host.session) {
            match event {
                Event::Joined { seat, role, owned } => {
                    self.host.joined.insert(seat, (role, owned));
                }
                Event::Absent { seat, .. } | Event::Gone { seat, .. } => {
                    panic!("seat {seat} left at tick {now}: no client dropped")
                }
                Event::Request { .. } => unreachable!("run_requests runs the requests"),
            }
        }
        for (seat, entity, input) in self.host.net.take_inputs(now) {
            let mut params = input;
            params.insert("entity".to_owned(), json!(entity.0));
            self.host
                .session
                .run("sim.input", &Value::Object(params))
                .unwrap();
            assert!(self.host.joined[&seat].1.contains(&entity));
        }
    }

    /// Gives the client `index` a record to carry with its next frame, for the tick its
    /// host aims at: one move in a world that steps on its input.
    fn give(&mut self, index: usize, input: Value) {
        let Some(input) = input.as_object() else {
            panic!("the input is not an object: {input}");
        };
        self.peers[index].next_input = Some(input.clone());
    }

    /// The ticks `ticks`, one after the other.
    fn run(&mut self, ticks: std::ops::RangeInclusive<u64>) {
        for now in ticks {
            self.tick(now);
        }
    }

    /// A quiet stretch, for what is on its way to arrive.
    fn settle(&mut self, ticks: u64) {
        let from = self.now + 1;
        self.run(from..=from + ticks - 1);
    }

    /// The part of `net.state` of the seat that plays `entity`; `None` until it joined.
    fn seat_state(&self, entity: EntityId) -> Option<Value> {
        let seat = self
            .host
            .joined
            .iter()
            .find(|(_, (_, owned))| owned.contains(&entity))
            .map(|(seat, _)| *seat)?;
        let state = self.host.net.state_json(self.now);
        state["seats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["seat"] == json!(seat))
            .cloned()
    }

    fn terrain(&self) -> Option<Terrain> {
        self.host.session.current_world().terrain.clone()
    }

    /// `net.state` of the seat of the client `index`; null until it is seated.
    fn seat_state_by_index(&self, index: usize) -> Value {
        let seat = self.peers[index]
            .client
            .welcome()
            .map(|welcome| u64::from(welcome.seat));
        let state = self.host.net.state_json(self.now);
        state["seats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["seat"].as_u64() == seat)
            .cloned()
            .unwrap_or(Value::Null)
    }
}

/// A client's prediction, after it received the tick's packets: reconcile with the owner
/// states that arrived, start or restart the predictor over the world the client shows when
/// that changed, and predict the tick `tick`.
fn predict(peer: &mut Peer, now: u64, tick: u64) {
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
        let mut p = Predictor::start(peer.client.shown_world(), own, at, &exact, None).unwrap();
        for t in at + 1..tick {
            p.predict(t, None, proxies.clone()).unwrap();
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
            p.predict(tick, None, proxies).unwrap();
        }
        peer.predicted.push((now, p.tick(), p.state().unwrap()));
    }
}

#[test]
fn a_sculpt_on_the_server_reaches_the_clients_and_their_predictions_are_the_server_s_again() {
    let (world, ids) = field();
    assert_eq!(ground(&world, 0.0, 0.0), 0.0);
    let mut lab = Lab::new(&world, true);
    let on = lab.connect(&world, "on", Role::Player, true);
    let far = lab.connect(&world, "far", Role::Player, false);
    lab.run(1..=SCULPT - 1);
    assert_eq!(lab.peers[on].client.state(), ClientState::Seated);
    assert!(
        lab.peers[on].predictor.is_some(),
        "the player does not predict"
    );

    // The server sculpts in play: a bump of a metre, three metres in radius, under the
    // first player's character.
    lab.host_command(
        "terrain.sculpt",
        json!({"op": "raise", "center": [0, 0], "radius_m": 3, "strength_m": 1}),
    );
    lab.run(SCULPT..=SCULPT + 60);
    // Two strokes in one tick, far from every character and outside the first player's cells.
    lab.host_command(
        "terrain.sculpt",
        json!({"op": "raise", "center": [30, 30], "radius_m": 6, "strength_m": 2}),
    );
    lab.host_command(
        "terrain.sculpt",
        json!({"op": "raise", "center": [40, 40], "radius_m": 6, "strength_m": 2}),
    );
    lab.run(SCULPT + 61..=SCULPT + 120);
    // The first of the two goes again: the later ones move up.
    lab.host_command("terrain.remove_edit", json!({"index": 1}));
    // A client that joins after all that.
    let late = lab.connect(&world, "late", Role::Player, false);
    assert!(on == 0 && far == 1 && late == 2);
    lab.run(JOIN_AT..=END);

    // The server sculpted, and its character stands on the bump.
    let server = lab.host.session.current_world();
    let top = ground(server, 0.0, 0.0);
    assert!((top - 1.0).abs() < 1e-9, "the bump is {top} m high");
    let standing = server.entity(ids[0]).unwrap().position[1];
    assert!(
        (standing - top).abs() < 1e-3,
        "the server's character stands at {standing}, the bump at {top}"
    );
    let strokes = server.terrain.as_ref().map(|t| t.edits.len());
    assert_eq!(strokes, Some(2), "the server keeps {strokes:?} strokes");

    // Every client's terrain is the server's, and the ground answers the same on a client as
    // on the server: the one on the bump, the one whose cells hold none of it, and the one
    // that joined after.
    let server_readings = readings(server);
    for index in [on, far, late] {
        let peer = &lab.peers[index];
        assert_eq!(peer.client.state(), ClientState::Seated, "client {index}");
        assert_eq!(
            peer.client.shown_world().terrain,
            server.terrain,
            "client {index}: the terrain held is not the server's"
        );
        assert_eq!(
            readings(&peer.client.shown_world()),
            server_readings,
            "client {index}: the ground answers otherwise than the server's"
        );
    }
    // Each plays the character it was connected for.
    for (index, entity) in [(on, ids[0]), (far, ids[1]), (late, ids[2])] {
        let owned = lab.peers[index]
            .client
            .welcome()
            .map_or(&[][..], |welcome| welcome.owned.as_slice());
        assert!(owned.contains(&entity), "client {index} plays {owned:?}");
    }
    // What it cost: the strokes, not samples. The client far off was told every stroke; the
    // joiner holds them from its join edit.
    for (entity, least) in [(ids[0], 4), (ids[1], 4), (ids[2], 1)] {
        let told = lab.seat_state(entity).expect("the seat joined");
        let document = &told["document"];
        let edits = document["terrain_edits"].as_u64().unwrap_or(0);
        assert!(
            edits >= least,
            "the seat of {entity:?} was told {edits} terrain edits, under {least}: {document}"
        );
        let bytes = document["terrain_bytes"].as_u64().unwrap_or(0);
        assert!(
            bytes <= EDIT_BYTES_MAX * edits,
            "{bytes} bytes over {edits} edits: {document}"
        );
        eprintln!(
            "sculpt: the seat of {entity:?} was told {edits} terrain edits of {bytes} bytes, \
             {} strokes",
            document["terrain_strokes_sent"].as_u64().unwrap_or(0)
        );
    }
    assert_eq!(
        lab.peers[on].client.state_json()["document"]["terrain_edits"],
        json!(4),
        "the player's own count of the terrain edits it applied"
    );

    // The player on the bump: the lift was not to be foreseen, so it was corrected while the
    // stroke was under way; from a round trip after it reached the client on, every tick it
    // predicts is the server's state to the bit, and nothing is corrected again.
    let peer = &lab.peers[on];
    let stats = *peer.predictor.as_ref().unwrap().stats();
    let settled = SCULPT + 2 * ROUND_TRIP;
    eprintln!(
        "sculpt: the prediction {stats:?}; corrections {:?}",
        peer.corrections
    );
    let mut compared = 0;
    for (made_at, tick, state) in &peer.predicted {
        if *tick <= settled || *tick > END {
            continue;
        }
        let server = &lab.host.exact[tick][&ids[0]];
        assert!(
            state.same(server),
            "at {made_at}, tick {tick}: predicted {state:?}, the server's {server:?}"
        );
        compared += 1;
    }
    assert!(compared > 200, "{compared} ticks compared");
    for (made_at, of) in &peer.corrections {
        assert!(
            *of <= settled,
            "a correction of tick {of} at {made_at}, after the stroke reached the client"
        );
    }
    assert!(
        !peer.corrections.is_empty(),
        "the lift was foreseen: the sculpt changed nothing on the server"
    );
    for index in [far, late] {
        assert_eq!(lab.peers[index].client.stats().bad_messages, 0);
    }
}

#[test]
fn strokes_added_removed_and_undone_in_the_editor_reach_the_clients() {
    let (world, _) = field();
    let mut lab = Lab::new(&world, false);
    let gm = lab.connect(&world, "gm", Role::GameMaster, false);
    let player = lab.connect(&world, "player", Role::Player, false);
    lab.settle(SETTLE);
    for index in [gm, player] {
        assert_eq!(lab.peers[index].client.state(), ClientState::Seated);
    }
    let holds = |lab: &Lab, index: usize| {
        lab.peers[index]
            .client
            .world()
            .terrain
            .clone()
            .expect("the client holds a terrain")
    };
    assert_eq!(holds(&lab, player).edits.len(), 0);

    // Three strokes between two ticks: one edit carries all three, as the strokes a
    // trigger's scripts make in one tick do.
    for (op, params) in [
        (
            "raise",
            json!({"center": [0, 0], "radius_m": 3, "strength_m": 1}),
        ),
        (
            "flatten",
            json!({"center": [20, 20], "radius_m": 8, "height_m": 0.5}),
        ),
        (
            "noise",
            json!({"center": [-20, 0], "radius_m": 10, "strength_m": 2, "seed": 4}),
        ),
    ] {
        let mut params = params;
        params["op"] = json!(op);
        lab.host.session.run("terrain.sculpt", &params).unwrap();
    }
    lab.host_changed();
    lab.settle(SETTLE);
    let server = lab.terrain().expect("the server holds a terrain");
    assert_eq!(server.edits.len(), 3);
    for index in [gm, player] {
        assert_eq!(holds(&lab, index), server, "client {index}: three strokes");
    }
    let told = lab.seat_state_by_index(player);
    assert_eq!(
        told["document"]["terrain_edits"],
        json!(1),
        "one edit carries the three strokes: {told}"
    );

    // The editor takes the last back: the list is shorter again.
    lab.host.session.undo().unwrap();
    lab.host_changed();
    lab.settle(SETTLE);
    let server = lab.terrain().expect("the server holds a terrain");
    assert_eq!(server.edits.len(), 2);
    for index in [gm, player] {
        assert_eq!(holds(&lab, index), server, "client {index}: one undone");
    }
    // And does it again.
    lab.host.session.redo().unwrap();
    lab.host_changed();
    lab.settle(SETTLE);
    let server = lab.terrain().expect("the server holds a terrain");
    assert_eq!(server.edits.len(), 3);
    for index in [gm, player] {
        assert_eq!(holds(&lab, index), server, "client {index}: done again");
    }

    // The game master, over the network: a layer to paint with, and a paint that names it,
    // then the first stroke removed. The rest of the recipe travels with the strokes.
    lab.peers[gm]
        .client
        .request(
            "terrain.layers",
            json!({"layers": [{"name": "dirt", "color": [0.2, 0.15, 0.095]}]}),
        )
        .unwrap();
    lab.settle(SETTLE);
    lab.peers[gm]
        .client
        .request(
            "terrain.paint",
            json!({"layer": "dirt", "center": [0, 20], "radius_m": 6}),
        )
        .unwrap();
    lab.settle(SETTLE);
    lab.peers[gm]
        .client
        .request("terrain.remove_edit", json!({"index": 0}))
        .unwrap();
    lab.settle(SETTLE);
    let replies = lab.peers[gm].client.take_replies();
    assert_eq!(replies.len(), 3, "{replies:?}");
    assert!(
        replies.iter().all(|(_, result)| result.is_ok()),
        "{replies:?}"
    );
    let server = lab.terrain();
    let server = server.as_ref().expect("the server holds a terrain");
    assert_eq!(server.layers.len(), 1);
    assert_eq!(server.edits.len(), 3, "the bump went, the paint came");
    assert_eq!(server.edits[2].op(), "paint");
    for index in [gm, player] {
        let held = holds(&lab, index);
        assert_eq!(held.layers, server.layers, "client {index}: the layers");
        assert_eq!(held.edits, server.edits, "client {index}: the strokes");
        assert_eq!(
            readings(lab.peers[index].client.world()),
            readings(lab.host.session.current_world()),
            "client {index}: the ground answers otherwise than the server's"
        );
    }
    // The terrain cleared: gone on the clients too.
    lab.host_command("terrain.clear", json!({}));
    lab.settle(SETTLE);
    assert!(lab.terrain().is_none());
    for index in [gm, player] {
        assert!(
            lab.peers[index].client.world().terrain.is_none(),
            "client {index} still holds a terrain"
        );
    }
    for index in [gm, player] {
        assert_eq!(lab.peers[index].client.stats().bad_messages, 0);
    }
}

/// A sculpt undone with `sim.undo`, in a world that steps on its input: the running world
/// goes back to the end of the turn before, the stroke with it, and the clients' ground
/// follows. The server takes the difference of the terrain it described and the one it
/// holds at every sync, whatever brought the change: a command, an undo, a turn taken back.
#[test]
fn a_sculpt_undone_with_sim_undo_leaves_the_clients_too() {
    let (mut world, _) = field();
    world.view.turn_based = true;
    world.validate().unwrap();
    let mut lab = Lab::new(&world, true);
    lab.host.turn_based = true;
    let player = lab.connect(&world, "player", Role::Player, false);
    lab.settle(SETTLE);
    assert_eq!(lab.peers[player].client.state(), ClientState::Seated);
    // One move: the player's character steps a tick, and one only: the next frames carry no
    // record, and a frame without a move steps nothing.
    lab.give(player, json!({"forward": 1.0}));
    lab.settle(ROUND_TRIP);
    assert_eq!(
        lab.host.session.live().map(|sim| sim.tick()),
        Some(1),
        "one move, one tick: {}",
        lab.peers[player].client.state_json()
    );
    // The bump, in play.
    lab.host_command(
        "terrain.sculpt",
        json!({"op": "raise", "center": [0, 0], "radius_m": 3, "strength_m": 1}),
    );
    lab.settle(ROUND_TRIP);
    assert!((ground(lab.host.session.current_world(), 0.0, 0.0) - 1.0).abs() < 1e-3);
    assert_eq!(
        lab.peers[player]
            .client
            .world()
            .terrain
            .as_ref()
            .map(|terrain| terrain.edits.len()),
        Some(1),
        "the client holds the stroke"
    );
    // The turn taken back: the server's ground is flat again, and the client's with it.
    lab.host_command("sim.undo", json!({}));
    lab.settle(ROUND_TRIP);
    let server = lab.host.session.current_world();
    assert!(
        ground(server, 0.0, 0.0).abs() < 1e-3,
        "the undo took the stroke back on the server"
    );
    assert_eq!(lab.peers[player].client.world().terrain, server.terrain);
    assert_eq!(
        readings(lab.peers[player].client.world()),
        readings(server),
        "the client's ground answers otherwise than the server's"
    );
    assert_eq!(lab.peers[player].client.stats().bad_messages, 0);
}

/// A bake makes a heightmap whose samples are the server's alone: no message can carry them,
/// so the change is not sent, is counted once, and the clients keep the ground they were last
/// given. When the server's terrain moves on to one they can hold, the difference from what
/// they hold goes out.
#[test]
fn a_baked_heightmap_the_clients_cannot_hold_is_counted_and_the_clients_keep_their_ground() {
    let (world, _) = field();
    let mut lab = Lab::new(&world, true);
    let player = lab.connect(&world, "player", Role::Player, false);
    lab.settle(SETTLE);
    lab.host_command(
        "terrain.sculpt",
        json!({"op": "raise", "center": [0, 0], "radius_m": 3, "strength_m": 1}),
    );
    lab.settle(SETTLE);
    let held = lab.peers[player].client.world().terrain.clone();
    assert_eq!(held.as_ref().map(|terrain| terrain.edits.len()), Some(1));
    let told = lab.host.net.stats().terrain_edits;
    assert_eq!(told, 1, "the stroke went out once");

    // Baked in play: a heightmap of the ground as it stands, its samples the server's.
    lab.host_command("terrain.bake", json!({}));
    lab.settle(SETTLE);
    let server = lab.host.session.current_world().terrain.clone().unwrap();
    assert!(
        matches!(server.source, TerrainSource::Heightmap { .. }),
        "{server:?}"
    );
    // The client keeps the stroke it was given: the same ground, answered as before.
    assert_eq!(lab.peers[player].client.world().terrain, held);
    assert!((ground(lab.peers[player].client.world(), 0.0, 0.0) - 1.0).abs() < 1e-3);
    assert_eq!(lab.peers[player].client.stats().bad_messages, 0);
    // Counted once, over the ticks that follow, and said.
    assert_eq!(lab.host.net.stats().terrain_edits_unsent, 1);
    assert_eq!(lab.host.net.stats().terrain_edits, told);
    let state = lab.host.net.state_json(lab.now);
    assert_eq!(state["terrain_clients_hold"], json!(false), "{state}");

    // The server's terrain moves on to one the clients can hold: what they hold is taken as
    // it was, and the difference goes out.
    lab.host_command(
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 1, "height_m": 0}),
    );
    lab.settle(SETTLE);
    let server = lab.host.session.current_world().terrain.clone();
    assert_eq!(lab.peers[player].client.world().terrain, server);
    assert_eq!(lab.host.net.stats().terrain_edits_unsent, 1);
    let state = lab.host.net.state_json(lab.now);
    assert_eq!(state["terrain_clients_hold"], json!(true), "{state}");
    assert!(ground(lab.peers[player].client.world(), 0.0, 0.0).abs() < 1e-9);
}
