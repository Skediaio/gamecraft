//! The fall of a body in a shared game, over the loopback (`docs/design/networking.md`, *In
//! a shared game*; `docs/design/death.md`, *State and picture*).
//!
//! The server decides how a body falls; a client never runs the corpses' world and never
//! chooses a fall. What a client is told: the frame of the box in every replica while the body
//! moves, and the fall and the pose it rests in once each, reliably. So, with nothing lost,
//! with a tenth lost, and over 150 ms each way:
//!
//! - a body at rest lies where the server's record has it, within the quantisation (a
//!   millimetre, a step of a turn), and what a client asks of it says the same;
//! - one that joins, or comes near, later sees the body lie at once and nothing played, and a
//!   body out of a client's sight is nothing to it, through the filters too;
//! - a client's own character that goes down is shown by the server's word, and its prediction
//!   is not compared with it;
//! - the bytes: nothing more for a character that stands, little while it falls, nothing once
//!   it rests and the word is acknowledged.
//!
//! A host writes what it is told into its simulation as the window does: a session whose falls
//! are given (`Session::set_falls_given`), given the records of the tick
//! (`Session::give_falls`, of `NetClient::falls_at`) before every step.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use gamecraft_engine::Session;
use gamecraft_math::{DQuat, DVec3};
use gamecraft_net::fall::FALL_NAME_MAX_BYTES;
use gamecraft_net::packet::packet_type;
use gamecraft_net::{
    ClientId, ClientState, Event, Exact, Hello, INTERP_TICKS, Link, Loopback, NetClient, NetError,
    NetServer, PROTOCOL_VERSION, Pose, Predictor, Profile, Role, SeatState, ServerConfig,
    SessionConfig, capture, exact_states,
};
use gamecraft_sim::DT;
use gamecraft_sim::collapse::{FallStage, Fallen};
use gamecraft_world::{
    BodySide, Character, ClipFall, Component, EntityDraft, EntityId, FallStance, Health, LiesOn,
    Model, ModelClip, Terrain, TerrainSource, World,
};
use serde_json::{Map, Value, json};

const FINGERPRINT: u64 = 0x00fa_1100_2026_1227;
const ENGINE: &str = "test-engine";
/// How far ahead of the server's tick a player stamps its input.
const LEAD: u64 = 12;
/// Within this a client's record is the server's at rest: the millimetre of the word, and the
/// rounding of the metres it is read back to.
const REST_M: f64 = 0.0015;
/// A step of a turn is 0.0055 degrees: an axis of the box is within this of the server's.
const REST_AXIS: f64 = 1e-4;
/// Per peer: the last render tick and turn it showed of a fall, and the most an axis of that
/// turn moved in a tick.
type Shown = (Option<(u64, [f64; 4])>, f64);
/// How much further an axis of the box may move in a tick on a client than the server's did in
/// its ticks about the render tick: a client shows a tick between two states, and the states
/// come every third tick, so a tick's move is at most a third of a packet's interval's, with
/// the interpolation's rounding on top, and a step of a turn (`REST_AXIS`) of noise: a still
/// body's replicas wobble by a step. A lying box's turn is mixed as a turn (`Pose::lerp_turn`):
/// mixed angle by angle, a box on its face moved its axes by a third of a turn between two
/// states where the server's moved a tenth.
const AXIS_SLACK: f64 = 1.25;

struct Place {
    world: World,
    ana: EntityId,
    bo: EntityId,
    men: Vec<EntityId>,
    cy: EntityId,
}

/// A flat world of 256 metres: Ana's character and Bo's ten metres apart, `men` more in a row
/// two metres east of Bo, and Cy's at `cy_at`. Every character has health; with `falling` each
/// has `collapse`, and falls when it goes down.
fn place(men: usize, falling: bool, cy_at: [f64; 3]) -> Place {
    let mut world = World::new("fall", 17);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    let mut add = |name: &str, position: [f64; 3]| {
        let character = if falling {
            Character::falling()
        } else {
            Character::default()
        };
        world
            .add_entity(EntityDraft {
                name: name.to_owned(),
                position,
                components: vec![
                    Component::Character(character),
                    Component::Health(Health::default()),
                ],
                ..EntityDraft::default()
            })
            .unwrap()
    };
    let ana = add("Ana", [60.0, 0.0, 60.0]);
    let bo = add("Bo", [70.0, 0.0, 60.0]);
    let cy = add("Cy", cy_at);
    let men = (0..men)
        .map(|n| add(&format!("man{n}"), [72.0 + 2.0 * n as f64, 0.0, 62.0]))
        .collect();
    Place {
        world,
        ana,
        bo,
        men,
        cy,
    }
}

impl Place {
    /// Every character the host keeps the record of, by tick.
    fn watched(&self) -> Vec<EntityId> {
        [self.ana, self.bo]
            .into_iter()
            .chain(self.men.iter().copied())
            .chain([self.cy])
            .collect()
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

fn config() -> SessionConfig {
    SessionConfig {
        fingerprint: FINGERPRINT,
        engine: ENGINE.to_owned(),
        open_game_master: true,
        ..SessionConfig::default()
    }
}

/// The server's host: the engine's session, the network session, and what every tick said.
struct Host {
    session: Session,
    net: NetServer,
    /// The server's record of each fallen character, by tick.
    fallen: BTreeMap<EntityId, Vec<(u64, Fallen)>>,
    /// Where each character stood, by tick.
    at: BTreeMap<EntityId, Vec<(u64, [f64; 3])>>,
    /// The exact state of each character, by tick.
    exact: BTreeMap<EntityId, Vec<(u64, Exact)>>,
    /// Bytes sent to each connection, by tick: state and session packets.
    bytes: BTreeMap<u32, BTreeMap<u64, usize>>,
}

impl Host {
    fn new(place: &Place, enter_m: f64, leave_m: f64) -> Host {
        let mut session = Session::new(place.world.clone());
        session.run("sim.start", &json!({})).unwrap();
        let replication = ServerConfig {
            enter_m,
            leave_m,
            ..ServerConfig::default()
        };
        let net = NetServer::new(config(), replication, session.document()).unwrap();
        let watched: Vec<EntityId> = place.watched();
        Host {
            session,
            net,
            fallen: watched.iter().map(|id| (*id, Vec::new())).collect(),
            at: watched.iter().map(|id| (*id, Vec::new())).collect(),
            exact: watched.iter().map(|id| (*id, Vec::new())).collect(),
            bytes: BTreeMap::new(),
        }
    }

    fn tick(&self) -> u64 {
        self.session.live().map_or(0, |sim| sim.tick())
    }

    /// The ticks from the next one to `n` after it.
    fn next(&self, n: u64) -> RangeInclusive<u64> {
        let from = self.tick() + 1;
        from..=from + n
    }

    fn of_tick<T>(kept: &[(u64, T)], tick: u64) -> Option<&T> {
        kept.binary_search_by_key(&tick, |(at, _)| *at)
            .ok()
            .and_then(|at| kept.get(at))
            .map(|(_, value)| value)
    }

    fn fallen_at(&self, id: EntityId, tick: u64) -> Option<&Fallen> {
        Host::of_tick(self.fallen.get(&id)?, tick)
    }

    fn at_tick(&self, id: EntityId, tick: u64) -> Option<[f64; 3]> {
        Host::of_tick(self.at.get(&id)?, tick).copied()
    }

    fn exact_at(&self, id: EntityId, tick: u64) -> Option<&Exact> {
        Host::of_tick(self.exact.get(&id)?, tick)
    }

    /// The first tick the character `id` rested in.
    fn rest_tick(&self, id: EntityId) -> Option<u64> {
        self.fallen
            .get(&id)?
            .iter()
            .find(|(_, f)| f.stage == FallStage::Resting)
            .map(|(at, _)| *at)
    }

    /// The tick the character `id` went down in.
    fn since_tick(&self, id: EntityId) -> Option<u64> {
        self.fallen.get(&id)?.first().map(|(_, f)| f.since_tick)
    }

    /// Keeps what the tick `now` said of every character watched.
    fn note(&mut self, now: u64, watched: &[EntityId]) {
        let sim = self.session.live().unwrap();
        for (id, kept) in &mut self.fallen {
            if let Some(fallen) = sim.fallen(*id) {
                kept.push((now, fallen.clone()));
            }
        }
        for (id, kept) in &mut self.at {
            if let Some(entity) = sim.world().entity(*id) {
                kept.push((now, entity.position));
            }
        }
        for (id, exact) in exact_states(sim, watched) {
            if let Some(kept) = self.exact.get_mut(&id) {
                kept.push((now, exact));
            }
        }
    }

    fn over(by_tick: Option<&BTreeMap<u64, usize>>, ticks: RangeInclusive<u64>) -> usize {
        by_tick
            .into_iter()
            .flat_map(|by_tick| by_tick.range(ticks.clone()))
            .map(|(_, bytes)| bytes)
            .sum()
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
    /// Whether it predicts its own character, and its predictor once it runs.
    predict: bool,
    predictor: Option<Predictor>,
    /// The world version its predictor took, and the newest exact state of its own character.
    version: u64,
    last_exact: Option<(u64, Exact)>,
    /// Each correction: the local tick it was made at and the server's tick it was of.
    corrections: Vec<(u64, u64)>,
    /// Its requests' replies, in order.
    replies: Vec<(u64, Result<Value, String>)>,
}

fn peer(conn: u32, client: NetClient, profile: Profile, seed: u64) -> Peer {
    Peer {
        conn: ClientId(conn),
        client,
        down: Loopback::new(profile, seed),
        up: Loopback::new(profile, seed + 100),
        sent: BTreeMap::new(),
        predict: false,
        predictor: None,
        version: 0,
        last_exact: None,
        corrections: Vec::new(),
        replies: Vec::new(),
    }
}

impl Peer {
    fn seat(&self) -> u32 {
        self.client.welcome().expect("seated").seat
    }
}

/// Runs the server and `peers` for the ticks `ticks`, as a host pumps them: the clients'
/// packets in, their requests and inputs, the step, what the step said noted for the seats,
/// the packets out, and each client's own tick (what it shows, its prediction, its input).
/// `act` gives each peer's input per tick, and may read the host.
fn run(
    host: &mut Host,
    peers: &mut [Peer],
    watched: &[EntityId],
    ticks: RangeInclusive<u64>,
    act: impl FnMut(usize, u64, &mut NetClient, &Host) -> Option<Map<String, Value>>,
) {
    run_with(host, peers, watched, ticks, act, |_, _| {});
}

/// [`run`], and `each` sees every peer after its client's tick, to turn a link.
fn run_with(
    host: &mut Host,
    peers: &mut [Peer],
    watched: &[EntityId],
    ticks: RangeInclusive<u64>,
    mut act: impl FnMut(usize, u64, &mut NetClient, &Host) -> Option<Map<String, Value>>,
    mut each: impl FnMut(usize, &mut Peer),
) {
    for now in ticks {
        for peer in peers.iter_mut() {
            while let Some(frame) = peer.up.receive(now) {
                host.net
                    .receive(now, peer.conn, &frame, host.session.current_world())
                    .unwrap();
            }
        }
        for event in host.net.run_requests(now, &mut host.session) {
            match event {
                Event::Joined { .. } | Event::Absent { .. } | Event::Gone { .. } => (),
                Event::Request { .. } => panic!("run_requests runs the requests"),
            }
        }
        for (_seat, entity, input) in host.net.take_inputs(now) {
            let mut params = input;
            params.insert("entity".to_string(), json!(entity.0));
            host.session
                .run("sim.input", &Value::Object(params))
                .unwrap();
        }
        host.session.run("sim.step", &json!({"ticks": 1})).unwrap();
        assert_eq!(host.tick(), now);
        // What a host notes after a step, as `Serving` does.
        host.net.compensate(now, &mut host.session);
        host.net.note_shots(now, &host.session);
        host.net.note_messages(now, &host.session);
        let replicas = capture(host.session.live().unwrap());
        host.net.note_owners(now, host.session.live().unwrap());
        host.net.note_falls(host.session.live().unwrap());
        host.note(now, watched);
        for (conn, frame) in host.net.send(now, host.session.current_world(), &replicas) {
            *host
                .bytes
                .entry(conn.0)
                .or_default()
                .entry(now)
                .or_default() += frame.len();
            // A peer left out of `peers` has dropped: what is sent to it is lost.
            if let Some(peer) = peers.iter_mut().find(|peer| peer.conn == conn) {
                peer.down.send(now, frame).unwrap();
            }
        }
        for (index, peer) in peers.iter_mut().enumerate() {
            while let Some(frame) = peer.down.receive(now) {
                peer.client.receive(&frame).unwrap();
            }
            peer.replies.extend(peer.client.take_replies());
            let input = act(index, now, &mut peer.client, host);
            let stamped = input.as_ref().map(|input| (now + LEAD, input));
            if let Some((tick, input)) = &stamped {
                peer.sent.insert(*tick, (*input).clone());
            }
            predict(peer, now, now + LEAD, input.as_ref());
            for frame in peer.client.send(now, stamped).unwrap() {
                peer.up.send(now, frame).unwrap();
            }
            each(index, peer);
        }
    }
}

/// A client's prediction, as a window's goes: the server's states of its character compared
/// with what it predicted (unless the character fell: the server's word says where the body
/// lies, and nothing of it is predicted), and the falls of the tick written into the
/// prediction before every tick.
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
        if peer.client.fall(own).is_some() {
            continue;
        }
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
    // As a window's: the fall's tick on this client's own clock, settled when the word came
    // and kept, before the tick the prediction is about to step.
    peer.client.settle_falls(render, tick);
    let falls = peer.client.falls_shown_from(render, tick);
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
        p.session_mut().give_falls(falls);
        if tick > p.tick() {
            p.predict(tick, input, proxies).unwrap();
        }
    }
}

/// A session over what the client shows, one tick in, with the server's falls written into it
/// as a window's does: what a client's readings answer.
fn reading(peer: &Peer) -> Session {
    let render = peer.client.render_tick();
    let mut shown = Session::new(peer.client.shown_world());
    shown.run("sim.start", &json!({})).unwrap();
    shown.set_falls_given(true);
    shown.give_falls(peer.client.falls_at(render));
    shown
        .run("sim.step", &json!({"ticks": 1, "hash": false}))
        .unwrap();
    shown.give_falls(peer.client.falls_at(render));
    shown
}

/// Downs a character by a command, as a game master or a trigger does.
fn kill(host: &mut Host, id: EntityId) {
    host.session
        .run(
            "entity.set_component",
            &json!({"id": id.0, "component": {"type": "health", "max": 100, "current": 0}}),
        )
        .unwrap();
}

fn clean() -> Profile {
    Profile {
        latency_ticks: 0,
        jitter_ticks: 0,
        loss_per_mille: 0,
        duplicate_per_mille: 0,
    }
}

fn profiles() -> Vec<(&'static str, Profile)> {
    vec![
        (
            "nothing lost, no latency",
            Profile {
                latency_ticks: 0,
                jitter_ticks: 0,
                loss_per_mille: 0,
                duplicate_per_mille: 0,
            },
        ),
        (
            "a tenth lost, 60 ms",
            Profile {
                latency_ticks: 3,
                jitter_ticks: 2,
                loss_per_mille: 100,
                duplicate_per_mille: 0,
            },
        ),
        (
            "150 ms each way",
            Profile {
                latency_ticks: 9,
                jitter_ticks: 0,
                loss_per_mille: 0,
                duplicate_per_mille: 0,
            },
        ),
    ]
}

/// Ana and Bo as players, near each other; Cy a player far away at first; a master, who reads
/// everything. Everybody seated.
fn seated(place: &Place, enter_m: f64, leave_m: f64, profile: Profile) -> (Host, Vec<Peer>) {
    let mut host = Host::new(place, enter_m, leave_m);
    let mut peers = Vec::new();
    for (n, (name, role)) in [
        ("ana", Role::Player),
        ("bo", Role::Player),
        ("cy", Role::Player),
        ("master", Role::GameMaster),
    ]
    .into_iter()
    .enumerate()
    {
        let conn = n as u32 + 1;
        host.net.connect(ClientId(conn)).unwrap();
        let client = NetClient::new(hello(name, role), place.world.clone()).unwrap();
        peers.push(peer(conn, client, profile, u64::from(conn) * 11));
    }
    let watched = place.watched();
    run(&mut host, &mut peers, &watched, 1..=60, |_, _, _, _| None);
    for peer in &peers {
        assert_eq!(peer.client.state(), ClientState::Seated);
    }
    // The master watches the bodies from close by, as a person at a window would.
    for peer in &mut peers {
        if peer.client.welcome().unwrap().role == Role::GameMaster {
            peer.client
                .request("net.view", json!({"points": [[65.0, 1.7, 60.0]]}))
                .unwrap();
        }
    }
    let ticks = host.next(6);
    run(&mut host, &mut peers, &watched, ticks, |_, _, _, _| None);
    // Index 0 plays Ana, 1 Bo, 2 Cy, 3 the master: found by who was given what, for the
    // seats are claimed in the order the hellos reached the server.
    let plays = |peer: &Peer, id: EntityId| peer.client.welcome().unwrap().owned == vec![id];
    peers.sort_by_key(|peer| {
        [place.ana, place.bo, place.cy]
            .iter()
            .position(|id| plays(peer, *id))
            .unwrap_or(3)
    });
    assert!(plays(&peers[0], place.ana));
    assert!(plays(&peers[1], place.bo));
    assert!(plays(&peers[2], place.cy));
    (host, peers)
}

fn close(a: [f64; 3], b: [f64; 3], within: f64) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= within)
}

/// How far apart two turns are: the most the box's axis and its front differ, in metres of a
/// unit vector.
fn turn_apart(a: [f64; 4], b: [f64; 4]) -> f64 {
    [DVec3::Y, DVec3::NEG_Z, DVec3::X]
        .into_iter()
        .map(|axis| {
            (
                DQuat::from_array(a) * axis - DQuat::from_array(b) * axis,
                axis,
            )
                .0
                .length()
        })
        .fold(0.0, f64::max)
}

/// What a client shows of the fall of `id` at its render tick, against the server's record of
/// that tick. Before the fall it is the body standing where its replica has it; after the word
/// came, the server's within the interpolation; at rest, the server's within the quantisation.
fn check(client: &NetClient, host: &Host, id: EntityId, now: u64, allowance: u64) {
    let render = client.render_tick();
    let shown = client.fallen_at(id, render);
    let ours = host.fallen_at(id, render);
    let word = client.fall(id).cloned();
    match (ours, word) {
        (None, _) => {
            // Before the tick it went down in: standing in the box it began in, or not yet
            // told; never lying.
            if let Some(shown) = shown {
                assert_eq!(
                    shown.stage,
                    FallStage::Falling,
                    "tick {now}, render {render}"
                );
                assert!(
                    axis(shown.pose.rotation, DVec3::Y).y > 0.999,
                    "tick {now}: upright before the fall, {:?}",
                    shown.pose
                );
            }
        }
        (Some(_), None) => {
            // The word is on its way.
            let since = host.since_tick(id).expect("it fell");
            assert!(
                now <= since + allowance,
                "tick {now}: the client was told nothing of the fall that began at {since}"
            );
        }
        (Some(ours), Some(word)) => {
            let theirs = shown.expect("a word and a state: a record");
            assert_eq!(theirs.since_tick, ours.since_tick, "tick {now}");
            assert_eq!(theirs.fall, ours.fall, "tick {now}");
            assert_eq!(theirs.own, ours.own, "tick {now}");
            assert_eq!(theirs.lies, ours.lies, "tick {now}");
            assert_eq!(theirs.began_prone(), ours.began_prone(), "tick {now}");
            assert!(
                close(theirs.size, ours.size, REST_M),
                "tick {now}: the box {:?} against {:?}",
                theirs.size,
                ours.size
            );
            assert!(
                close(theirs.began_in(), ours.began_in(), REST_M),
                "tick {now}: the box it began in {:?} against {:?}",
                theirs.began_in(),
                ours.began_in()
            );
            assert!(
                (theirs.down_s() - ours.down_s()).abs() <= DT,
                "tick {now}: the swing {} against {}",
                theirs.down_s(),
                ours.down_s()
            );
            let mut within = 0.02;
            match ours.stage {
                FallStage::Resting => {
                    let Some(_rest) = word.rest else {
                        // The pose it rests in is on its way.
                        let rest = host.rest_tick(id).expect("it rests");
                        assert!(
                            now <= rest + allowance,
                            "tick {now}: the client was told nothing of the rest of tick {rest}"
                        );
                        return;
                    };
                    assert_eq!(theirs.stage, FallStage::Resting, "tick {now}");
                    assert!(
                        close(theirs.pose.position, ours.pose.position, REST_M),
                        "tick {now}: at rest {:?} against {:?}",
                        theirs.pose.position,
                        ours.pose.position
                    );
                    assert!(
                        turn_apart(theirs.pose.rotation, ours.pose.rotation) < REST_AXIS,
                        "tick {now}: at rest the turn is {:?} against {:?}",
                        theirs.pose.rotation,
                        ours.pose.rotation
                    );
                    within = REST_M;
                }
                stage => {
                    // Moving: between two states, on the line. The stage is a sample's.
                    if stage == FallStage::Settling {
                        within = 0.08;
                    }
                    assert!(
                        close(theirs.pose.position, ours.pose.position, within),
                        "tick {now}, {stage:?}: {:?} against {:?}",
                        theirs.pose.position,
                        ours.pose.position
                    );
                    let turn_within = if stage == FallStage::Settling {
                        0.06
                    } else {
                        0.03
                    };
                    // While the body settles it still turns fast: between two samples the
                    // line lags it by what it moved in a packet's interval.
                    assert!(
                        turn_apart(theirs.pose.rotation, ours.pose.rotation) < turn_within,
                        "tick {now}, {stage:?}: the turn is {:?} against {:?}",
                        theirs.pose.rotation,
                        ours.pose.rotation
                    );
                    let stages_around = [
                        host.fallen_at(id, render.saturating_sub(INTERP_TICKS + 3)),
                        host.fallen_at(id, render),
                    ];
                    assert!(
                        stages_around
                            .iter()
                            .any(|at| at.is_some_and(|f| f.stage == theirs.stage)),
                        "tick {now}: the client says {:?}, the server {stage:?}",
                        theirs.stage
                    );
                }
            }
            // Where its entity is: on the ground under the end of the box, as the server has it.
            let world = client.world_at(render);
            let entity = world.entity(id).expect("it holds the body");
            let feet = host.at_tick(id, render).expect("the server has it");
            assert!(
                close(entity.position, feet, within),
                "tick {now}: the entity at {:?}, the server's at {:?}",
                entity.position,
                feet
            );
            let turned = (entity.rotation_y_deg - ours.yaw_deg()).rem_euclid(360.0);
            assert!(
                turned < 0.01 || turned > 359.99,
                "tick {now}: the entity turned {} against {}",
                entity.rotation_y_deg,
                ours.yaw_deg()
            );
        }
    }
}

fn axis(rotation: [f64; 4], axis: DVec3) -> DVec3 {
    DQuat::from_array(rotation) * axis
}

/// No axis of the box moves more in a tick on a client than the server's did in a tick, times
/// `AXIS_SLACK`: what a client shows of the fall of `id` moved its axes between two render
/// ticks it showed, per render tick, against the most the server's moved in any one tick of the
/// fall. A client shows a tick between two states of the server, which come a packet late, so
/// over a span it lays the server's way of a span before it: per tick is the fair measure, and
/// a mix as a turn keeps it within the server's own moves. Mixed angle by angle, a box on its
/// face moved its axes by a third of a turn between two states where the server's moved a
/// tenth. `shown` keeps, per peer, the last render tick and turn it showed; `server` the most
/// the server moved in a tick.
fn axis_moves(
    client: &NetClient,
    host: &Host,
    id: EntityId,
    index: usize,
    shown: &mut [Shown; 4],
    server: &mut f64,
) {
    let render = client.render_tick();
    let Some(shown_now) = client.fallen_at(id, render) else {
        return;
    };
    if let (Some(ours), Some(before)) = (
        host.fallen_at(id, render),
        host.fallen_at(id, render.saturating_sub(1)),
    ) {
        *server = server.max(turn_apart(ours.pose.rotation, before.pose.rotation));
    }
    let Some((last, most)) = shown.get_mut(index) else {
        return;
    };
    if let Some((last_render, last_turn)) = *last
        && render > last_render
        // Measured from the tick the server's record exists on both ends: the fall itself.
        && host.fallen_at(id, last_render).is_some()
    {
        let ticks = (render - last_render) as f64;
        let a_tick = turn_apart(shown_now.pose.rotation, last_turn) / ticks;
        *most = most.max(a_tick);
        assert!(
            a_tick <= *server * AXIS_SLACK + REST_AXIS,
            "peer {index}, render {last_render} to {render}: the client's box moved {a_tick:.5} \
             a tick, the server's at most {server:.5}"
        );
    }
    *last = Some((render, shown_now.pose.rotation));
}
#[test]
fn a_body_that_falls_reaches_the_clients_and_lies_at_rest_where_the_server_has_it() {
    for (name, profile) in profiles() {
        let place = place(0, true, [200.0, 0.0, 200.0]);
        let (mut host, mut peers) = seated(&place, 1000.0, 1100.0, profile);
        let bo = place.bo;
        kill(&mut host, bo);
        let fell = host.tick() + 1;
        let latency = u64::from(profile.latency_ticks + profile.jitter_ticks);
        let allowance = 2 * latency + 90;
        let watched = place.watched();
        let mut moving: Vec<usize> = Vec::new();
        let mut last_shown: [Shown; 4] = [(None, 0.0); 4];
        let mut last_server = 0.0_f64;
        let ticks = host.tick() + 1..=fell + 420;
        run(
            &mut host,
            &mut peers,
            &watched,
            ticks,
            |index, now, client, host| {
                if index == 3 {
                    return None;
                }
                check(client, host, bo, now, allowance);
                axis_moves(client, host, bo, index, &mut last_shown, &mut last_server);
                if client.fall(bo).is_some()
                    && client
                        .fallen_at(bo, client.render_tick())
                        .is_some_and(|f| f.stage != FallStage::Resting)
                    && !moving.contains(&index)
                {
                    moving.push(index);
                }
                None
            },
        );
        let rest = host.rest_tick(bo).expect("it rests");
        assert_eq!(host.since_tick(bo), Some(fell));
        let worst = last_shown.iter().map(|(_, most)| *most).fold(0.0, f64::max);
        println!(
            "{name}: the client's axes moved at most {worst:.4} a tick, the server's at most \
             {last_server:.4} (slack {AXIS_SLACK})"
        );
        for (index, peer) in peers.iter().enumerate() {
            let word = peer.client.fall(bo).expect("told of the fall");
            assert!(
                word.rest.is_some(),
                "{name}, peer {index}: told where it rests"
            );
            assert_eq!(word.since_tick, fell);
            let stats = host.net.seat_stats(peer.seat()).unwrap();
            assert!(
                stats.falls_sent >= 2,
                "{name}, peer {index}: told at the fall and at rest: {}",
                stats.falls_sent
            );
            assert_eq!(stats.falls_dropped, 0, "{name}, peer {index}");
            if index < 3 {
                assert!(
                    moving.contains(&index),
                    "{name}, peer {index}: saw it fall, not only lie"
                );
            }
        }
        let ana = host.net.seat_stats(peers[0].seat()).unwrap();
        eprintln!(
            "{name}: fell at {fell}, rested at {rest}; Ana was told {} words of {} bytes",
            ana.falls_sent, ana.fall_bytes
        );
    }
}

#[test]
fn a_joiner_and_whoever_comes_near_see_the_body_lie_at_once_and_nothing_played() {
    let place = place(0, true, [200.0, 0.0, 200.0]);
    let (mut host, mut peers) = seated(&place, 1000.0, 1100.0, clean());
    let bo = place.bo;
    kill(&mut host, bo);
    let watched = place.watched();
    let ticks = host.next(300);
    run(&mut host, &mut peers, &watched, ticks, |_, _, _, _| None);
    let rest = host.rest_tick(bo).expect("at rest");
    // Dana joins late, and watches from nowhere in particular.
    host.net.connect(ClientId(5)).unwrap();
    let mut dana = peer(
        5,
        NetClient::new(hello("dana", Role::Spectator), place.world.clone()).unwrap(),
        clean(),
        55,
    );
    dana.client
        .request("net.view", json!({"points": [[66.0, 1.7, 60.0]]}))
        .unwrap();
    peers.push(dana);
    let mut seen = 0;
    let ticks = host.next(120);
    run(
        &mut host,
        &mut peers,
        &watched,
        ticks,
        |index, now, client, _| {
            if index != 4 {
                return None;
            }
            let render = client.render_tick();
            if let Some(shown) = client.fallen_at(bo, render) {
                assert!(render > rest, "tick {now}: it shows {render}");
                assert!(
                    shown.since_tick < render,
                    "tick {now}: nothing is played, the fall began at {}",
                    shown.since_tick
                );
                assert_eq!(shown.stage, FallStage::Resting, "tick {now}: at once");
                seen += 1;
            }
            None
        },
    );
    assert!(seen > 0, "the joiner was told of the fall");
    let stats = host.net.seat_stats(peers[4].seat()).unwrap();
    assert_eq!(stats.falls_sent, 1, "one word, with the pose it rests in");
    assert_eq!(
        peers[4].client.fall(bo).unwrap().rest,
        peers[0].client.fall(bo).unwrap().rest,
        "the same rest as who watched it fall"
    );
}

#[test]
fn a_body_out_of_sight_is_nothing_to_a_client_until_it_comes_near_again() {
    // Cy stands 55 metres from Bo: out of sight at 50, kept in sight to 60.
    // Cy stands 60 metres north of Bo, out of sight (a body enters at 50 and is kept to 60):
    // in by walking south (yaw 180), out by walking north (yaw 0), and in again.
    let place = place(0, true, [70.0, 0.0, 0.0]);
    let (mut host, mut peers) = seated(&place, 50.0, 60.0, clean());
    let bo = place.bo;
    kill(&mut host, bo);
    let watched = place.watched();
    let south = json!({"forward": 1.0, "yaw_deg": 180})
        .as_object()
        .unwrap()
        .clone();
    let north = json!({"forward": 1.0, "yaw_deg": 0})
        .as_object()
        .unwrap()
        .clone();
    let ticks = host.next(300);
    run(&mut host, &mut peers, &watched, ticks, |_, _, _, _| None);
    let mut told = Vec::new();
    let mut was = None;
    // South into sight, north out of it, south again; then still.
    for (leg, input, length) in [
        (0, Some(south.clone()), 420),
        (1, Some(north.clone()), 900),
        (2, Some(south.clone()), 900),
        (3, None, 60),
    ] {
        let ticks = host.next(length);
        run(
            &mut host,
            &mut peers,
            &watched,
            ticks,
            |index, now, client, host| {
                if index != 2 {
                    return None;
                }
                let holds = client.fall(bo).is_some();
                if let Some(frame) = client.fall(bo) {
                    let rest = frame.rest.expect("tick {now}: told with where it rests");
                    if let Some(shown) = client.fallen_at(bo, client.render_tick()) {
                        // Nothing is played: the fall began long before the tick it shows, and
                        // the body is in the pose it rests in, within the quantisation.
                        assert!(
                            shown.since_tick + 60 < client.render_tick(),
                            "tick {now}: it shows {} and the fall began at {}",
                            client.render_tick(),
                            shown.since_tick
                        );
                        let at = rest.at_mm.map(gamecraft_net::replica::mm_to_m);
                        assert!(
                            close(shown.pose.position, at, REST_M),
                            "tick {now}: {:?} against the rest {:?}",
                            shown.pose.position,
                            at
                        );
                        let stage = host
                            .fallen_at(bo, client.render_tick())
                            .map(|fallen| fallen.stage);
                        assert_eq!(Some(shown.stage), stage, "tick {now}");
                    }
                } else {
                    assert!(
                        client.fallen_at(bo, client.render_tick()).is_none(),
                        "tick {now}: nothing of a body out of sight"
                    );
                    assert!(
                        client.world().entity(bo).is_none(),
                        "tick {now}: nor its record"
                    );
                }
                if was != Some(holds) {
                    told.push((leg, now, holds));
                    was = Some(holds);
                }
                input.clone()
            },
        );
    }
    assert_eq!(
        told.iter()
            .map(|(leg, _, holds)| (*leg, *holds))
            .collect::<Vec<_>>(),
        vec![(0, false), (0, true), (1, false), (2, true)],
        "out of sight, in, out, and in again: {told:?}"
    );
    let stats = host.net.seat_stats(peers[2].seat()).unwrap();
    assert_eq!(stats.falls_sent, 2, "{stats:?}");
    assert_eq!(stats.falls_dropped, 1, "{stats:?}");
}

/// Three runs over the same ticks: nobody dies; eight men die without `collapse`; eight men
/// die with it. What the last sends over the second is the fall's own.
#[test]
fn the_bytes_a_falling_body_costs_and_none_at_rest() {
    fn sent(falling: bool, die: bool) -> (u64, Option<u64>, BTreeMap<u64, usize>) {
        let place = place(8, falling, [200.0, 0.0, 200.0]);
        let (mut host, mut peers) = seated(&place, 1000.0, 1100.0, clean());
        let men = place.men.clone();
        if die {
            for id in &men {
                kill(&mut host, *id);
            }
        }
        let since = host.tick() + 1;
        let watched = place.watched();
        run(
            &mut host,
            &mut peers,
            &watched,
            since..=since + 900,
            |_, _, _, _| None,
        );
        let rest = men.iter().filter_map(|id| host.rest_tick(*id)).max();
        let conn = peers[0].conn.0;
        let words = host.net.seat_stats(peers[0].seat()).unwrap().fall_bytes;
        eprintln!(
            "{} {}: {} bytes of words",
            if falling { "falling" } else { "lying" },
            if die { "dead" } else { "alive" },
            words
        );
        let _ = words;
        (
            since,
            rest,
            host.bytes.get(&conn).cloned().unwrap_or_default(),
        )
    }
    let (since, _, alive) = sent(true, false);
    let (_, _, lain) = sent(false, true);
    let (_, rest, fallen) = sent(true, true);
    let rest = rest.expect("they rest");
    let settled = rest + 60;
    let fall_ticks = settled - since;
    let fall_bytes = i64::try_from(Host::over(Some(&fallen), since..=settled)).unwrap()
        - i64::try_from(Host::over(Some(&lain), since..=settled)).unwrap();
    let per_body_s = fall_bytes as f64 / 8.0 / (fall_ticks as f64 * DT);
    let peak = (since..=settled)
        .map(|t| {
            i64::try_from(fallen.get(&t).copied().unwrap_or(0)).unwrap()
                - i64::try_from(lain.get(&t).copied().unwrap_or(0)).unwrap()
        })
        .max()
        .unwrap_or(0);
    let still = settled + 60..=settled + 360;
    let rest_bytes = i64::try_from(Host::over(Some(&fallen), still.clone())).unwrap()
        - i64::try_from(Host::over(Some(&alive), still.clone())).unwrap();
    eprintln!(
        "eight bodies falling: {} bytes over {} ticks, {per_body_s:.0} bytes a second a body, at \
         most {peak} bytes in one tick for eight; at rest and acknowledged: {rest_bytes} bytes \
         over {} ticks for eight, where eight standing cost {}",
        fall_bytes,
        fall_ticks,
        still.end() - still.start() + 1,
        Host::over(Some(&alive), still.clone())
    );
    // Little while it falls: its replica's difference, a few hundred bytes a second a body, a
    // sixtieth of a packet's budget; at rest, nothing.
    assert!(per_body_s < 400.0, "{per_body_s} bytes a second a body");
    // Nothing once at rest and acknowledged: not a byte over eight standing men.
    assert_eq!(rest_bytes, 0);
}

#[test]
fn a_client_s_own_character_that_goes_down_is_shown_by_the_server_s_word() {
    let place = place(0, true, [200.0, 0.0, 200.0]);
    let (mut host, mut peers) = seated(&place, 1000.0, 1100.0, clean());
    peers[0].predict = true;
    let ana = place.ana;
    let watched = place.watched();
    let ticks = host.next(90);
    run(&mut host, &mut peers, &watched, ticks, |index, _, _, _| {
        (index == 0).then(|| {
            json!({"forward": 1.0, "yaw_deg": 0})
                .as_object()
                .unwrap()
                .clone()
        })
    });
    assert!(peers[0].predictor.is_some(), "it predicts");
    kill(&mut host, ana);
    let fell = host.tick() + 1;
    run(
        &mut host,
        &mut peers,
        &watched,
        fell..=fell + 420,
        |index, _, _, _| {
            (index == 0).then(|| {
                json!({"forward": 1.0, "yaw_deg": 0})
                    .as_object()
                    .unwrap()
                    .clone()
            })
        },
    );
    let predicted = peers[0]
        .predictor
        .as_ref()
        .and_then(|p| p.session().live())
        .and_then(|sim| sim.fallen(ana))
        .expect("the prediction holds the server's record")
        .clone();
    // What the client shows is the render tick's, a few ticks behind the server's.
    let render = peers[0].client.render_tick();
    let ours = host.fallen_at(ana, render).expect("at rest on the server");
    // The tick it began at is the server's put on the window's own clock, as the window gives
    // it: the same shift as the record the client shows of it.
    let shown = peers[0]
        .client
        .falls_shown_from(render, peers[0].predictor.as_ref().unwrap().tick());
    assert_eq!(predicted.since_tick, shown[&ana].since_tick);
    assert!(
        predicted.since_tick.abs_diff(ours.since_tick) < LEAD + INTERP_TICKS + 8,
        "the server's {} moved by the window's lead: {}",
        ours.since_tick,
        predicted.since_tick
    );
    assert_eq!(predicted.fall, ours.fall);
    // The stage as the window shows it on its own clock: at rest there once the swing is
    // done, though the tick it shows (behind) still says settling.
    assert_eq!(predicted.stage, shown[&ana].stage);
    assert_eq!(predicted.rested, shown[&ana].rested);
    assert!(close(predicted.pose.position, ours.pose.position, REST_M));
    // Its prediction was not compared with the server's word once that came: a correction
    // costs the ticks since, every tick, for a body that lies a millimetre from the word.
    let compared_after = peers[0]
        .corrections
        .iter()
        .filter(|(now, _)| *now > fell + 30)
        .count();
    assert_eq!(compared_after, 0, "{:?}", peers[0].corrections);
    // And it would have been, every tick: the state the prediction holds is the word's
    // millimetres, not the server's bits.
    let held = peers[0]
        .predictor
        .as_ref()
        .and_then(|p| p.session().live())
        .and_then(|sim| sim.character_state(ana))
        .map(|state| Exact::of(&state))
        .expect("its state");
    let server = host.exact_at(ana, host.tick()).expect("the server's");
    assert!(!held.same(server), "{held:?} against {server:?}");
    assert!(close(held.position, server.position, REST_M));
    assert!(
        peers[0]
            .client
            .fall(ana)
            .is_some_and(|word| word.rest.is_some())
    );
}

#[test]
fn what_a_client_asks_says_the_body_lies_where_the_server_says_and_a_far_one_nothing() {
    let place = place(0, true, [200.0, 0.0, 200.0]);
    let (_, lossy) = profiles().into_iter().nth(1).expect("the lossy profile");
    // Sight of 50 metres: Cy, far away, holds nothing of Bo.
    let (mut host, mut peers) = seated(&place, 50.0, 60.0, lossy);
    let bo = place.bo;
    kill(&mut host, bo);
    let watched = place.watched();
    let ticks = host.next(450);
    run(&mut host, &mut peers, &watched, ticks, |_, _, _, _| None);
    // The world goes on (Ana paces) so that the clients' clocks pass the rest: a clock stands
    // still while nothing it holds changes.
    let ticks = host.next(120);
    run(&mut host, &mut peers, &watched, ticks, |index, _, _, _| {
        (index == 0).then(|| {
            json!({"forward": 1.0, "yaw_deg": 90})
                .as_object()
                .unwrap()
                .clone()
        })
    });
    assert!(
        peers[..3]
            .iter()
            .take(2)
            .chain(peers[3..].iter())
            .all(|peer| peer.client.render_tick() > host.rest_tick(bo).unwrap()),
        "every clock passed the rest: {:?}",
        peers
            .iter()
            .map(|peer| peer.client.render_tick())
            .collect::<Vec<_>>()
    );
    // Ana's client asks, over a session whose falls are given, as a window's does.
    let mut shown = reading(&peers[0]);
    // The client answers of its render tick, a few ticks behind the server's: the server's
    // record of that tick is what it is held to.
    let render = peers[0].client.render_tick();
    let record = host
        .fallen_at(bo, render)
        .expect("the server's record of that tick");
    let mine = json!({
        "fallen": {
            "since_tick": record.since_tick,
            "fall": record.fall,
            "own": record.own,
            "stage": record.stage.name(),
            "lies": record.lies.name(),
            "to_deg": record.to_deg,
            "at": record.pose.position,
            "rotation": record.pose.rotation,
            "size": record.size,
        }
    });
    let theirs = shown.run("entity.get", &json!({"id": bo.0})).unwrap();
    for key in ["since_tick", "fall", "own", "stage", "lies"] {
        assert_eq!(
            mine["fallen"][key], theirs["fallen"][key],
            "{key}: {theirs}"
        );
    }
    let at = |value: &Value| -> [f64; 3] {
        [
            value["fallen"]["at"][0].as_f64().unwrap(),
            value["fallen"]["at"][1].as_f64().unwrap(),
            value["fallen"]["at"][2].as_f64().unwrap(),
        ]
    };
    assert!(
        close(at(&mine), at(&theirs), REST_M),
        "{} against {}",
        mine["fallen"]["at"],
        theirs["fallen"]["at"]
    );
    let rotation = |value: &Value, axis: DVec3| -> DVec3 {
        axis_fn(
            [
                value["fallen"]["rotation"][0].as_f64().unwrap(),
                value["fallen"]["rotation"][1].as_f64().unwrap(),
                value["fallen"]["rotation"][2].as_f64().unwrap(),
                value["fallen"]["rotation"][3].as_f64().unwrap(),
            ],
            axis,
        )
    };
    for axis in [DVec3::Y, DVec3::NEG_Z, DVec3::X] {
        assert!(
            (rotation(&mine, axis) - rotation(&theirs, axis)).length() < REST_AXIS,
            "{axis}"
        );
    }
    assert!(
        (mine["fallen"]["to_deg"].as_f64().unwrap() - theirs["fallen"]["to_deg"].as_f64().unwrap())
            .abs()
            < 0.006
    );
    // What it lies on is the simulation's own to find: a client is told none of it.
    assert_eq!(theirs["fallen"]["rests_on"], json!([]));
    // A ray down onto the middle of the body meets it at the same height.
    let [x, _, z] = at(&mine);
    let ray = json!({"origin": [x, 3.0, z], "direction": [0, -1, 0], "max_m": 5});
    let (mine, theirs) = (
        host.session.run("query.raycast", &ray).unwrap(),
        shown.run("query.raycast", &ray).unwrap(),
    );
    assert_eq!(mine["hit"], json!(true), "{mine}");
    assert_eq!(theirs["hit"], json!(true), "{theirs}");
    assert!(
        (mine["point"][1].as_f64().unwrap() - theirs["point"][1].as_f64().unwrap()).abs() < 0.01,
        "{} against {}",
        mine["point"],
        theirs["point"]
    );
    // `sim.state` lists it at rest.
    let state = shown.run("sim.state", &json!({})).unwrap();
    let row = state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == json!(bo.0))
        .expect("listed");
    assert_eq!(row["fallen"]["stage"], json!("resting"), "{row}");
    // Through the server, a player far away is told nothing of it: the reading is refused
    // with a sentence, and a ray at the body meets nothing.
    peers[2]
        .client
        .request("entity.get", json!({"id": bo.0}))
        .unwrap();
    let ticks = host.next(30);
    run(&mut host, &mut peers, &watched, ticks, |_, _, _, _| None);
    let reply = peers[2]
        .replies
        .iter()
        .find_map(|(_, reply)| reply.as_ref().err())
        .unwrap_or_else(|| panic!("refused: Cy's replies are {:?}", peers[2].replies))
        .clone();
    assert!(reply.contains("which is not known to this seat"), "{reply}");
    assert!(peers[2].client.fall(bo).is_none());
    peers[0]
        .client
        .request("query.raycast", ray.clone())
        .unwrap();
    peers[2]
        .client
        .request("query.raycast", ray.clone())
        .unwrap();
    let ticks = host.next(30);
    run(&mut host, &mut peers, &watched, ticks, |_, _, _, _| None);
    let ray_hit = |peer: &Peer| -> Value {
        peer.replies
            .iter()
            .rev()
            .find(|(_, reply)| reply.as_ref().is_ok_and(|value| value.get("hit").is_some()))
            .expect("a ray that names nobody is answered")
            .1
            .clone()
            .unwrap()
    };
    let (near, far) = (ray_hit(&peers[0]), ray_hit(&peers[2]));
    assert_eq!(near["hit"], json!(true), "Ana holds the body: {near}");
    assert_eq!(far["hit"], json!(false), "Cy does not: {far}");
}

fn axis_fn(rotation: [f64; 4], axis: DVec3) -> DVec3 {
    DQuat::from_array(rotation) * axis
}

#[test]
fn a_packet_of_the_protocol_before_this_one_is_refused_with_a_sentence() {
    let old = [PROTOCOL_VERSION - 1, 1, 0, 0];
    let error = packet_type(&old).unwrap_err();
    assert!(
        matches!(error, NetError::Version { got, want } if got == u8::from(PROTOCOL_VERSION - 1) && want == PROTOCOL_VERSION),
        "{error}"
    );
    let sentence = error.to_string();
    assert!(
        sentence.contains(&format!("protocol version {}", PROTOCOL_VERSION - 1)),
        "{sentence}"
    );
    assert!(
        sentence.contains(&format!("version {PROTOCOL_VERSION}")),
        "{sentence}"
    );
    let world = place(0, true, [200.0, 0.0, 200.0]).world;
    let mut client = NetClient::new(hello("ana", Role::Player), world).unwrap();
    assert!(
        matches!(
            client.receive(&old),
            Err(NetError::Version { got, want })
                if got == u8::from(PROTOCOL_VERSION - 1) && want == PROTOCOL_VERSION
        ),
        "a client refuses it alike"
    );
}

/// The tick a fall began at on a host's own clock is settled once, when the word came, and
/// kept: a window that predicts steps its own simulation every frame while the server's tick
/// it shows stands still (nothing it holds changes), and a shift worked out again each tick
/// would move the fall further back the longer the world is still, and the body rise to fall
/// again.
#[test]
fn a_fall_s_tick_on_the_window_s_own_clock_is_settled_once_and_kept() {
    let place = place(0, true, [200.0, 0.0, 200.0]);
    let (mut host, mut peers) = seated(&place, 1000.0, 1100.0, clean());
    let bo = place.bo;
    kill(&mut host, bo);
    let watched = place.watched();
    let ticks = host.next(300);
    run(&mut host, &mut peers, &watched, ticks, |_, _, _, _| None);
    let client = &mut peers[0].client;
    let render = client.render_tick();
    let server_since = host.since_tick(bo).unwrap();
    // Not settled: shown with the server's tick.
    assert_eq!(
        client.falls_shown_from(render, render)[&bo].since_tick,
        server_since
    );
    // The window's clock is 10 ahead of the tick it shows: settled so, once.
    client.settle_falls(render, render + 10);
    let since = client.falls_shown_from(render, render)[&bo].since_tick;
    assert_eq!(
        since,
        server_since + 10,
        "begun 10 ticks later on this clock"
    );
    // The world is still: the tick it shows stays, the window's clock runs on for seconds, and
    // the fall stays where it began on this clock.
    for ahead in [11_u64, 40, 400, 4000] {
        client.settle_falls(render, render + ahead);
        assert_eq!(
            client.falls_shown_from(render, render)[&bo].since_tick,
            since,
            "{ahead} ticks on"
        );
    }
    // That a body rests on this clock once its swing is done there, though the tick it shows
    // still says settling, is what the window's picture proves (a clock that stands still
    // while nothing changes): `net_pictures`' fall.
}

/// A client that drops and returns to its seat by its token is told of the bodies that lie
/// again: the seat forgets what it was told when it forgets the records it sent, so a client
/// that returns holds the word of a fall and the pose it rests in, and sees the body lie. Until
/// 2026-12-27 the seat kept `falls` when it cleared `records`, believed the returning client
/// knew, and the client showed the body standing in its box.
#[test]
fn a_client_that_returns_to_its_seat_is_told_again_of_the_bodies_that_lie() {
    let place = place(0, true, [200.0, 0.0, 200.0]);
    let (mut host, mut peers) = seated(&place, 1000.0, 1100.0, clean());
    let bo = place.bo;
    kill(&mut host, bo);
    let watched = place.watched();
    let ticks = host.next(300);
    run(&mut host, &mut peers, &watched, ticks, |_, _, _, _| None);
    assert!(
        peers[0]
            .client
            .fall(bo)
            .is_some_and(|word| word.rest.is_some())
    );
    // Ana drops: her connection is lost, and her seat goes absent.
    let token = peers[0].client.welcome().unwrap().token;
    let ana = peers.remove(0);
    host.net.disconnect(ana.conn).unwrap();
    let ticks = host.next(30);
    run(&mut host, &mut peers, &watched, ticks, |_, _, _, _| None);
    assert!(
        host.net
            .seats()
            .iter()
            .any(|(seat, _, state, _)| *seat == ana.seat() && *state == SeatState::Absent),
        "her seat is absent: {:?}",
        host.net.seats()
    );
    // She returns by her token, on a new connection.
    host.net.connect(ClientId(9)).unwrap();
    let returning = Hello {
        token,
        ..hello("ana", Role::Player)
    };
    let back = peer(
        9,
        NetClient::new(returning, place.world.clone()).unwrap(),
        clean(),
        99,
    );
    peers.insert(0, back);
    let mut seen = 0;
    let ticks = host.next(60);
    run(
        &mut host,
        &mut peers,
        &watched,
        ticks,
        |index, _, client, _| {
            if index == 0
                && let Some(shown) = client.fallen_at(bo, client.render_tick())
                && shown.stage == FallStage::Resting
            {
                seen += 1;
            }
            None
        },
    );
    let word = peers[0].client.fall(bo).expect("told of the fall again");
    assert!(word.rest.is_some(), "with the pose it rests in: {word:?}");
    assert!(seen > 0, "she sees it lie: {seen} ticks");
    assert_eq!(
        peers[0]
            .client
            .fallen_at(bo, peers[0].client.render_tick())
            .map(|f| f.stage),
        Some(FallStage::Resting)
    );
    let stats = host.net.seat_stats(peers[0].seat()).unwrap();
    assert!(
        stats.falls_sent >= 1,
        "a word sent to the seat since it returned: {stats:?}"
    );
}

/// The word of the rest, coming late, keeps the settled clock. A client that predicts steps its
/// own simulation every frame, and the shift that puts a fall's tick on that clock is settled
/// once, when the word of the fall came. The word of the rest is the same fall later, with
/// `since_tick` the same: until 2026-12-27 it replaced the first word with nothing settled, the
/// shift was worked out again with the clocks of that moment, and with the word late the fall
/// began again on the window's clock and the body rose to fall again.
#[test]
fn the_word_of_the_rest_coming_late_keeps_the_tick_the_fall_began_at_on_the_window_s_clock() {
    let place = place(0, true, [200.0, 0.0, 200.0]);
    let late = Profile {
        latency_ticks: 6,
        jitter_ticks: 2,
        loss_per_mille: 100,
        duplicate_per_mille: 0,
    };
    let (mut host, mut peers) = seated(&place, 1000.0, 1100.0, late);
    let bo = place.bo;
    let own = peers[0].client.welcome().unwrap().owned[0];
    // Ana is the one who predicts, as the player at a window does.
    peers[0].predict = true;
    kill(&mut host, bo);
    let watched = place.watched();
    let mut since: Option<u64> = None;
    let mut rest_at: Option<u64> = None;
    let late = std::cell::Cell::new(false);
    let ticks = host.next(200);
    run_with(
        &mut host,
        &mut peers,
        &watched,
        ticks,
        |index, now, client, _| {
            if index != 0 {
                return None;
            }
            let (has_rest, has_word) = client
                .fall(bo)
                .map_or((false, false), |word| (word.rest.is_some(), true));
            if has_word {
                if !has_rest && since.is_none() {
                    // The word of the fall came: the tick it began at on this clock, as a
                    // window settles it when the word comes.
                    let render = client.render_tick();
                    client.settle_falls(render, now + LEAD);
                    since = client
                        .falls_shown_from(render, now + LEAD)
                        .get(&bo)
                        .map(|fallen| fallen.since_tick);
                    // From now on everything to Ana is 40 ticks late, the word of the rest
                    // included.
                    late.set(true);
                }
                if has_rest && rest_at.is_none() {
                    rest_at = Some(now);
                }
            }
            None
        },
        |index, peer| {
            if index == 0 && late.get() {
                peer.down.set_profile(Profile {
                    latency_ticks: 40,
                    jitter_ticks: 0,
                    loss_per_mille: 0,
                    duplicate_per_mille: 0,
                });
            }
        },
    );
    let _ = own;
    let client = &peers[0].client;
    let word = client.fall(bo).expect("told of the fall and its rest");
    assert!(
        rest_at.is_some(),
        "the word of the rest came, 40 ticks late"
    );
    assert!(word.rest.is_some(), "with the pose it rests in");
    let render = client.render_tick();
    let shown = client.falls_shown_from(render, peers[0].predictor.as_ref().unwrap().tick());
    let since_now = shown[&bo].since_tick;
    assert_eq!(
        since_now,
        since.expect("the word of the fall came"),
        "the fall began at the same tick of this clock as before the word of the rest came"
    );
    // The body did not rise: at every tick after the rest, the box lay where it rests.
    let rest_y = client.fallen_at(bo, render).map(|f| f.pose.position[1]);
    assert!(rest_y.is_some_and(|y| y < 0.3), "lying: {rest_y:?}");
}

/// A pack may name a fall as long as it likes. The server never sends what a client refuses: a
/// clip's name too long for the wire travels as the engine's own fall, named by where the head
/// goes, and the client holds the word and shows the body where the server has it, with nothing
/// unread. Until 2026-12-27 the server sent the whole name and the client refused the message.
#[test]
fn a_fall_of_a_pack_with_a_name_too_long_for_the_wire_reaches_the_clients_as_the_engine_s_own() {
    let asset = "models/soldier.glb";
    let long = "die_down_the_stairs_and_over_the_railing";
    assert!(long.len() > FALL_NAME_MAX_BYTES);
    let mut place = place(0, false, [200.0, 0.0, 200.0]);
    place
        .world
        .entity_mut(place.bo)
        .unwrap()
        .set_component(Component::Model(Model::of(asset)));
    place
        .world
        .entity_mut(place.bo)
        .unwrap()
        .set_component(Component::Character(Character::falling()));
    place.world.set_model_clips(BTreeMap::from([(
        asset.to_string(),
        vec![ModelClip {
            name: long.to_string(),
            duration_s: 1.0,
            loops: false,
            fall: Some(Box::new(ClipFall {
                stance: vec![FallStance::Stand],
                hit_from: vec![BodySide::Back],
                moving: None,
                head: BodySide::Front,
                lies: LiesOn::Prone,
                down_s: 0.8,
                size: Some([0.7, 1.75, 0.3]),
            })),
        }],
    )]));
    let (mut host, mut peers) = seated(&place, 1000.0, 1100.0, clean());
    let bo = place.bo;
    // Ana predicts, as the player at a window does: her clock runs on while the tick she shows
    // may stand still.
    peers[0].predict = true;
    kill(&mut host, bo);
    let watched = place.watched();
    let ticks = host.next(300);
    run(&mut host, &mut peers, &watched, ticks, |_, _, _, _| None);
    // The server chose the pack's clip.
    let ours = host
        .fallen_at(bo, host.tick())
        .expect("at rest on the server");
    assert_eq!(ours.fall, long, "the pack's clip on the server");
    assert!(!ours.own);
    // The client holds it as the engine's own, named by where the head goes.
    for peer in &peers {
        let word = peer.client.fall(bo).expect("told of the fall");
        assert!(word.own, "the engine's own on the wire: {}", word.fall);
        assert_eq!(word.fall, "fall_front", "the head went forward");
        assert!(word.rest.is_some(), "with the pose it rests in");
        let state = peer.client.state_json();
        assert_eq!(state["document"]["falls_unread"], json!([]), "{state}");
    }
    // The body lies where the server has it: on the window's clock, a tick past the swing,
    // it rests (the tick it shows may stand still a few ticks before the rest).
    let render = peers[0].client.render_tick();
    let own_tick = peers[0].predictor.as_ref().unwrap().tick();
    let theirs = peers[0]
        .client
        .falls_shown_from(render, own_tick)
        .remove(&bo)
        .expect("shown at rest");
    assert_eq!(theirs.stage, FallStage::Resting);
    assert!(close(theirs.pose.position, ours.pose.position, REST_M));
    assert_eq!(theirs.lies, ours.lies);
    assert_eq!(theirs.fall, "fall_front", "the engine's own on the client");
    assert!(theirs.own);
}
