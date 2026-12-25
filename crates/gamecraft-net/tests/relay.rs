//! Peers meet at a relay over real sockets (`docs/design/rollback.md`, *The relay*): a
//! [`Relay`] bound on a free port of this machine, peers that are [`PeerSession`]s over
//! sockets, a relay that delays and loses what it forwards, and the oracle of every run an
//! equality: the state hash the peers end on, a late joiner included. A peer of another
//! world or of a taken seat, and bytes that are not a message, are refused or counted with a
//! sentence, never a panic.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::Session;
use gamecraft_engine::rollback::RollbackSettings;
use gamecraft_net::link::Link;
use gamecraft_net::rollback::Phase;
use gamecraft_net::{PeerEvent, PeerSession, Profile, Relay, SocketLink};
use gamecraft_world::{Character, Component, EntityDraft, EntityId, World};
use serde_json::{Value, json};

/// The ticks every peer steps (`RELAY_END_TICKS` names another).
fn end_ticks() -> u64 {
    std::env::var("RELAY_END_TICKS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(300)
}

/// The frames after the start when the third peer comes.
const LATE_AFTER: u64 = 60;

/// Three characters on flat ground, for three seats.
fn walkers() -> World {
    let mut world = World::new("relay-walkers", 9);
    world.terrain = Some(gamecraft_world::Terrain {
        size_m: 128.0,
        cell_m: 2.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    for (name, x) in [("ana", 60.0), ("ben", 66.0), ("cyd", 72.0)] {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: [x, 0.0, 60.0],
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world.validate().unwrap();
    world
}

fn playing(world: &World) -> Session {
    let mut session = Session::new(world.clone());
    session.run("sim.start", &Value::Null).unwrap();
    session
}

fn settings() -> RollbackSettings {
    RollbackSettings {
        peers: 3,
        input_delay_ticks: 2,
        ..RollbackSettings::default()
    }
}

fn entity(world: &World, name: &str) -> EntityId {
    world.find(name).unwrap()
}

/// A peer's end: its connection and its engine session.
struct End {
    peer: PeerSession,
    session: Session,
    own: EntityId,
    yaw: f64,
    events: Vec<PeerEvent>,
    /// Every refusal of a command, to fail the test on the first.
    errors: Vec<String>,
}

impl End {
    fn ended_refused(&self) -> bool {
        matches!(self.peer.phase(), Phase::Refused(_))
    }
}

impl End {
    fn connect(relay: &Relay, world: &World, seat: u8, own: &str, seed: u64) -> End {
        let own = entity(world, own);
        let mut session = playing(world);
        if seat == 0 {
            session.open_rollback(settings(), Some(vec![own])).unwrap();
        } else {
            session
                .join_rollback(settings(), usize::from(seat), Some(vec![own]))
                .unwrap();
        }
        let peer = PeerSession::connect(
            &relay.url(),
            settings(),
            seat,
            Some(vec![own]),
            &format!("peer{seat}"),
            world,
            seed,
        )
        .unwrap();
        End {
            peer,
            session,
            own,
            yaw: f64::from(seat) * 90.0,
            events: Vec::new(),
            errors: Vec::new(),
        }
    }

    fn runs(&mut self, command: &str, params: Value) {
        if let Err(e) = self.session.run(command, &params) {
            self.errors.push(format!(
                "{command}: {e}; tick {}; state {}",
                self.tick(),
                self.state()
            ));
        }
    }

    /// One frame: the relay is read, a record is given and a tick stepped once the session
    /// runs: nothing before the start or while the peer waits for another within the
    /// rollback window (a late joiner's handshake makes the others), and several ticks
    /// without input while the peer is behind the present (as a late joiner is). Then the
    /// packets go out.
    fn frame(&mut self, now: u64) {
        self.events
            .extend(self.peer.before_tick(now, &mut self.session));
        if self.peer.running() {
            let at = self.session.live().map_or(0, |sim| sim.tick());
            let rollback = self.session.rollback();
            let waiting = rollback
                .is_some_and(|rollback| !rollback.waiting_for(at.saturating_add(1)).is_empty());
            let catch_up = rollback.map_or(0, |rollback| rollback.catch_up_ticks());
            let ticks = if waiting || at >= end_ticks() {
                0
            } else {
                1 + catch_up
            };
            if ticks == 1 {
                let input = json!({
                    "entity": self.own.0,
                    "forward": 1,
                    "right": if at.is_multiple_of(2) { 1.0 } else { 0.75 },
                    "yaw_deg": self.yaw,
                });
                self.runs("sim.input", input);
            }
            self.runs("sim.step", json!({"ticks": ticks}));
        }
        let _ = self.peer.after_tick(now, &mut self.session);
    }

    fn refused_nothing(&self, who: &str) {
        assert!(self.errors.is_empty(), "{who}: {:?}", self.errors);
    }

    fn tick(&self) -> u64 {
        self.session.live().map_or(0, |sim| sim.tick())
    }

    fn hash(&mut self) -> String {
        format!("{:016x}", self.session.live().unwrap().state_hash())
    }

    fn state(&self) -> Value {
        self.peer.state_json(&self.session)
    }
}

#[test]
fn three_peers_meet_at_a_relay_over_sockets_and_end_on_one_hash_with_a_late_joiner() {
    // The walkers wear a model: each is one the simulation keeps as armed (`Sim::armed`),
    // which every peer's simulation must list as a walk over its world does, the late
    // joiner's and those that rolled back too.
    let mut world = walkers();
    let ids: Vec<EntityId> = world.entities().map(|e| e.id).collect();
    for id in ids {
        world
            .entity_mut(id)
            .unwrap()
            .set_component(Component::Model(gamecraft_world::Model::of(
                "models/body.glb",
            )));
    }
    world.validate().unwrap();
    let mut relay = Relay::bind("127.0.0.1:0", 3, &world).unwrap();
    relay.faults(Profile {
        latency_ticks: 2,
        jitter_ticks: 1,
        loss_per_mille: 50,
        duplicate_per_mille: 10,
    });
    // The session starts once both peers said hello (the start wait is let go then: the
    // sockets' threads take their own time); the third peer comes sixty frames later.
    relay.start_wait(u64::MAX);
    let mut a = End::connect(&relay, &world, 0, "ana", 1);
    let mut b = End::connect(&relay, &world, 1, "ben", 2);
    assert_eq!(a.peer.phase().name(), "connecting");
    let mut said = Vec::new();
    let mut late: Option<End> = None;
    let mut trace = Vec::new();
    let mut started_at: Option<u64> = None;
    let mut now = 0;
    let confirmed = |end: &End| {
        end.state()["confirmed_tick"]
            .as_u64()
            .is_some_and(|tick| tick >= end_ticks())
    };
    loop {
        now += 1;
        // The frames cross real sockets: every tick gives them a moment to arrive.
        std::thread::sleep(std::time::Duration::from_millis(1));
        if started_at.is_none()
            && *a.peer.phase() == Phase::Waiting
            && *b.peer.phase() == Phase::Waiting
        {
            relay.start_wait(0);
        }
        for event in relay.pump(now) {
            said.push(format!("now {now}: {}", event.line()));
        }
        a.frame(now);
        b.frame(now);
        if let Some(late) = late.as_mut() {
            late.frame(now);
        }
        if started_at.is_none() && a.peer.running() {
            started_at = Some(now);
        }
        if let Some(started_at) = started_at
            && now == started_at + LATE_AFTER
        {
            late = Some(End::connect(&relay, &world, 2, "cyd", 3));
        }
        if now % 100 == 0 {
            let brief = |end: &End| {
                let state = end.state();
                format!(
                    "tick {} phase {} confirmed {} desync {} rollbacks {} late {} links {:?}",
                    end.tick(),
                    state["phase"],
                    state["confirmed_tick"],
                    state["desync"],
                    state["rollbacks"],
                    state["late_inputs"],
                    state["links"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|link| format!(
                            "{}:{:?}/{:?}",
                            link["seat"], link["known_tick"], link["confirmed_tick"]
                        ))
                        .collect::<Vec<_>>()
                )
            };
            trace.push(format!(
                "now {now}: a [{}] b [{}] c [{}]",
                brief(&a),
                brief(&b),
                late.as_ref().map_or("-".to_string(), brief)
            ));
        }
        let failed = !a.errors.is_empty()
            || !b.errors.is_empty()
            || late.as_ref().is_some_and(|late| !late.errors.is_empty());
        if failed
            || late
                .as_ref()
                .is_some_and(|late| confirmed(&a) && confirmed(&b) && confirmed(late))
        {
            break;
        }
        let limit = started_at.map_or(2000, |started_at| started_at + end_ticks() + 1200);
        assert!(
            now < limit,
            "the session did not end; a {:?} b {:?}; trace: {trace:#?}",
            a.errors,
            b.errors
        );
    }
    a.refused_nothing("a");
    b.refused_nothing("b");
    let mut c = late.expect("the late joiner connected");
    a.refused_nothing("a");
    b.refused_nothing("b");
    c.refused_nothing("c");
    let hash_a = a.hash();
    let hash_b = b.hash();
    let hash_c = c.hash();
    assert_eq!(
        hash_a, hash_b,
        "a and b ended on another hash; relay said: {said:#?}"
    );
    assert_eq!(
        hash_a, hash_c,
        "the late joiner ended on another hash; relay said: {said:#?}"
    );
    for (who, end) in [("a", &a), ("b", &b), ("c", &c)] {
        assert_eq!(end.tick(), end_ticks(), "{who}");
        let sim = end.session.live().unwrap();
        let walked: Vec<EntityId> = sim
            .world()
            .entities()
            .filter(|e| e.model().is_some() && e.character().is_some())
            .map(|e| e.id)
            .collect();
        assert_eq!(walked.len(), 3, "{who}");
        assert_eq!(sim.armed(), walked.as_slice(), "{who}: the armed");
        assert_eq!(sim.out_nodes(), sim.out_nodes_by_a_walk(), "{who}");
        let state = end.state();
        assert_eq!(state["mode"], "relay", "{who}: {state}");
        assert_eq!(state["phase"], "running", "{who}: {state}");
        assert_eq!(state["desync"], Value::Null, "{who}: {state}");
        assert_eq!(state["confirmed_tick"], end_ticks(), "{who}: {state}");
        assert_eq!(state["relay"]["bad_frames"], 0, "{who}: {state}");
    }
    // The joiner replayed the confirmed ticks to its head, and stepped the ticks it was
    // behind after them without input.
    let caught_up = c.state()["catch_up_ticks"].as_u64().unwrap();
    assert!(
        (20..=70).contains(&c.peer.start_tick()),
        "the joiner replayed {} ticks",
        c.peer.start_tick()
    );
    assert!(caught_up >= c.peer.start_tick(), "{caught_up}");
    assert!(
        said.iter()
            .any(|line| line.contains("The session starts with peers 0, 1")),
        "{said:?}"
    );
    assert!(
        said.iter()
            .any(|line| line.contains("Peer 2 joined late and stands at tick")),
        "{said:?}"
    );
    assert!(
        a.events
            .iter()
            .any(|event| matches!(event, PeerEvent::Joined { seat: 2 }))
    );
    assert!(
        c.events
            .iter()
            .any(|event| matches!(event, PeerEvent::CaughtUp { .. })),
        "{:?}",
        c.events
    );
    assert_eq!(relay.stats().refused, 0, "{said:?}");
    let state = relay.state_json();
    let present = state["peers"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|peer| peer["state"] == "present")
        .count();
    assert_eq!(present, 3, "{state}");
    assert!(state["forwarded"].as_u64().unwrap() > 300, "{state}");
    assert_eq!(state["snapshots_asked"], 1, "{state}");
}

#[test]
fn a_peer_of_another_world_a_taken_seat_and_hostile_bytes_are_refused_or_counted() {
    let world = walkers();
    let mut other = walkers();
    other.name = "another-world".into();
    // The relay is told the world, so the stranger is refused whichever of the hellos the
    // relay takes first (the other order is made certain in
    // `a_stranger_whose_hello_comes_first_is_refused_and_the_worlds_peer_is_seated`).
    let mut relay = Relay::bind("127.0.0.1:0", 3, &world).unwrap();
    // The session starts twenty frames after the first hello with whoever is left: the
    // one peer that is right.
    relay.start_wait(20);
    let mut said = Vec::new();
    let mut now = 1;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    // The right peer is seated first, and the test waits for it: which of two peers asking
    // seat 0 the relay hears first is not kept by a loaded machine (5 of 50 runs pinned to
    // two cores under load, 2026-12-19), and nothing of what follows may depend on it.
    let mut a = End::connect(&relay, &world, 0, "ana", 1);
    while !a
        .events
        .iter()
        .any(|event| matches!(event, PeerEvent::Welcomed { .. }))
    {
        assert!(
            std::time::Instant::now() < deadline,
            "the right peer was not seated within 30 s: {}",
            a.state()
        );
        for event in relay.pump(now) {
            said.push(event.line());
        }
        a.frame(now);
        std::thread::sleep(std::time::Duration::from_millis(1));
        now += 1;
    }
    let mut stranger = End::connect(&relay, &other, 1, "ben", 2);
    let mut taken = End::connect(&relay, &world, 0, "cyd", 3);
    // A connection whose first frame is not a message.
    let mut noise = SocketLink::connect(&relay.url(), 4).unwrap();
    let _ = noise.send(now, vec![0xff, 0x00, 0x7f, 0x80, 0x01]);
    // The frames cross real sockets: every tick gives them a moment to arrive. The test
    // waits on the events and gives up after thirty seconds of wall time (on a slow, loaded
    // runner a tick takes longer: CI run 50486896804, 2026-12-19), saying where each stands.
    while !(stranger.ended_refused() && taken.ended_refused() && a.tick() >= 10) {
        assert!(
            std::time::Instant::now() < deadline,
            "not done within 30 s: a {}, stranger {}, taken {}",
            a.state(),
            stranger.state(),
            taken.state()
        );
        for event in relay.pump(now) {
            said.push(event.line());
        }
        for end in [&mut a, &mut stranger, &mut taken] {
            end.frame(now);
        }
        let _ = noise.receive(now);
        std::thread::sleep(std::time::Duration::from_millis(1));
        now += 1;
    }
    for (end, what) in [
        (&stranger, "the world differs"),
        (&taken, "seat 0 is taken, by"),
    ] {
        let state = end.state();
        assert_eq!(state["phase"], "refused", "{what}: {state}");
        let reason = state["reason"].as_str().unwrap();
        assert!(reason.contains(what), "{what}: {reason}");
        assert!(
            end.events
                .iter()
                .any(|event| matches!(event, PeerEvent::Refused(_))),
            "{what}"
        );
        assert!(end.peer.ended().is_some(), "{what}");
    }
    assert!(
        stranger.state()["reason"]
            .as_str()
            .unwrap()
            .contains("fingerprint"),
        "{}",
        stranger.state()["reason"]
    );
    // The stranger ended on the relay's card, before it said hello; a hello of another
    // world said all the same is the relay's own check (a peer that ignores the card).
    assert!(
        said.iter()
            .any(|line| line.contains("was refused: it left before its hello")),
        "{said:?}"
    );
    let mut rogue = SocketLink::connect(&relay.url(), 6).unwrap();
    let _ = rogue.receive(now);
    rogue
        .send(
            now,
            gamecraft_net::relay::Message::Hello {
                engine: gamecraft_net::engine(),
                fingerprint: gamecraft_net::fingerprint(&other),
                seat: 1,
                peers: 3,
                input_delay_ticks: 2,
                entities: None,
                name: "rogue".into(),
            }
            .encode()
            .unwrap(),
        )
        .unwrap();
    for _ in 0..100 {
        for event in relay.pump(now) {
            said.push(event.line());
        }
        // The end of the connection is seen once its last frame is taken.
        let _ = rogue.receive(now);
        if rogue.closed() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
        now += 1;
    }
    assert!(
        rogue.closed(),
        "the relay closed the rogue's connection: relay {}, said {:?}",
        relay.state_json(),
        said
    );
    assert!(
        said.iter()
            .any(|line| line.contains("was refused: the world differs")),
        "{said:?}"
    );
    assert!(
        said.iter()
            .any(|line| line.contains("was refused: seat 0 is taken")),
        "{said:?}"
    );
    assert!(
        said.iter()
            .any(|line| line.contains("A connection was refused")),
        "{said:?}"
    );
    let state = relay.state_json();
    // The stranger that left on the card, the one of the taken seat, the noise and the rogue.
    assert_eq!(state["refused"], 4, "{state}");
    assert!(state["bad_packets"].as_u64().unwrap() >= 1, "{state}");
    // The refused connections ended; the relay goes on with the one peer that is right:
    // it starts alone, the absent seats told left, and steps.
    a.refused_nothing("a");
    assert_eq!(a.state()["phase"], "running", "{}", a.state());
    assert!(a.tick() >= 10, "{}", a.state());
    assert!(
        said.iter()
            .any(|line| line.contains("The session starts with peer 0")),
        "{said:?}"
    );
}

/// The race of CI run 50486896804 (2026-12-19), made certain: the stranger's hello is the
/// first the relay takes. Before, the first hello taken was the session's: on a slow,
/// loaded runner the stranger's hello (seat 1, another world) reached the relay before the
/// right world's, it opened the session, the right peers were refused and the stranger ran
/// to tick 300. The relay is told the world the session plays: its fingerprint is compared
/// with every hello before it is seated, the first too, so whatever order the hellos come
/// in, a peer of another world is refused and never steps; and the world's peer that comes
/// after it is seated as the one the session started with.
#[test]
fn a_stranger_whose_hello_comes_first_is_refused_and_the_worlds_peer_is_seated() {
    use gamecraft_net::fingerprint;
    use std::time::{Duration, Instant};

    let world = walkers();
    let mut other = walkers();
    other.name = "another-world".into();
    let mut relay = Relay::bind("127.0.0.1:0", 3, &world).unwrap();
    // The session starts with whoever is there sixty ticks after the first hello.
    relay.start_wait(60);
    // The stranger is the only connection while its hello is taken.
    let mut stranger = End::connect(&relay, &other, 1, "ben", 2);
    let mut said = Vec::new();
    let mut now = 1;
    let deadline = Instant::now() + Duration::from_secs(30);
    while !stranger.ended_refused()
        && !stranger
            .events
            .iter()
            .any(|event| matches!(event, PeerEvent::Welcomed { .. }))
    {
        assert!(
            Instant::now() < deadline,
            "the stranger was neither refused nor welcomed within 30 s: {}",
            stranger.state()
        );
        for event in relay.pump(now) {
            said.push(event.line());
        }
        stranger.frame(now);
        std::thread::sleep(Duration::from_millis(1));
        now += 1;
    }
    let state = stranger.state();
    assert_eq!(
        state["phase"], "refused",
        "a peer of another world was welcomed: {state}"
    );
    // The relay sees the connection go without a hello, and says so.
    while relay.state_json()["pending"] != 0 {
        assert!(
            Instant::now() < deadline,
            "the relay did not take the stranger's connection within 30 s: {}",
            relay.state_json()
        );
        for event in relay.pump(now) {
            said.push(event.line());
        }
        std::thread::sleep(Duration::from_millis(1));
        now += 1;
    }
    assert!(
        state["reason"]
            .as_str()
            .unwrap()
            .contains("the world differs"),
        "{state}"
    );
    assert_eq!(stranger.tick(), 0, "the stranger never stepped: {state}");
    assert!(stranger.peer.ended().is_some(), "{state}");
    let state = relay.state_json();
    assert_eq!(
        state["fingerprint"],
        format!("{:016x}", fingerprint(&world)),
        "the relay's session is the world's, told when it was bound: {state}"
    );
    // The stranger ended on the card, without a hello. The relay's own check is tried with a
    // hello of another world said all the same: it is refused before it is seated.
    assert!(
        said.iter()
            .any(|line| line.contains("was refused: it left before its hello")),
        "{said:?}"
    );
    let mut rogue = SocketLink::connect(&relay.url(), 6).unwrap();
    let _ = rogue.receive(now);
    rogue
        .send(
            now,
            gamecraft_net::relay::Message::Hello {
                engine: gamecraft_net::engine(),
                fingerprint: fingerprint(&other),
                seat: 1,
                peers: 3,
                input_delay_ticks: 2,
                entities: None,
                name: "rogue".into(),
            }
            .encode()
            .unwrap(),
        )
        .unwrap();
    for _ in 0..100 {
        for event in relay.pump(now) {
            said.push(event.line());
        }
        // The end of the connection is seen once its last frame is taken.
        let _ = rogue.receive(now);
        if rogue.closed() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
        now += 1;
    }
    assert!(
        rogue.closed(),
        "the relay closed the rogue's connection: relay {}, said {:?}",
        relay.state_json(),
        said
    );
    assert!(
        said.iter()
            .any(|line| line.contains("was refused: the world differs: the session's fingerprint")),
        "{said:?}"
    );
    let state = relay.state_json();
    assert_eq!(state["refused"], 2, "the stranger and the rogue: {state}");
    assert_eq!(state["peers"][1]["state"], "absent", "{state}");
    // The world's peer comes after it and is the session's first: it starts alone, the
    // absent seats told left, and steps.
    let mut a = End::connect(&relay, &world, 0, "ana", 1);
    let deadline = Instant::now() + Duration::from_secs(30);
    while a.tick() < 10 {
        assert!(
            Instant::now() < deadline,
            "the world's peer did not play within 30 s: {}",
            a.state()
        );
        for event in relay.pump(now) {
            said.push(event.line());
        }
        a.frame(now);
        std::thread::sleep(Duration::from_millis(1));
        now += 1;
    }
    a.refused_nothing("a");
    assert_eq!(a.state()["phase"], "running", "{}", a.state());
    assert_eq!(a.state()["seat"], 0, "{}", a.state());
    assert!(
        said.iter()
            .any(|line| line.contains("The session starts with peer 0")),
        "{said:?}"
    );
}

/// A connection that said a right hello and then sends what no peer sends: bytes that are
/// no message, a frame that is no message, a packet of a tick far ahead, a record of a
/// character it does not play, a record beyond its delay, a packet for a seat that is not,
/// a frame too long, and a hello again. The relay counts what it drops, refuses the
/// connection with a sentence, and the other peer counts what was forwarded and plays on:
/// never a panic.
#[test]
fn a_seated_connection_sending_hostile_frames_is_counted_and_refused_and_the_other_plays_on() {
    use gamecraft_engine::rollback::PeerPacket;
    use gamecraft_net::relay::Message;
    use gamecraft_net::{MAX_PACKET_BYTES, engine, fingerprint};

    let world = walkers();
    let mut relay = Relay::bind("127.0.0.1:0", 3, &world).unwrap();
    relay.start_wait(20);
    let mut a = End::connect(&relay, &world, 0, "ana", 1);
    let mut rogue = SocketLink::connect(&relay.url(), 5).unwrap();
    let ana = entity(&world, "ana");
    let ben = entity(&world, "ben");
    rogue
        .send(
            1,
            Message::Hello {
                engine: engine(),
                fingerprint: fingerprint(&world),
                seat: 1,
                peers: 3,
                input_delay_ticks: 2,
                entities: Some(vec![ben]),
                name: "rogue".into(),
            }
            .encode()
            .unwrap(),
        )
        .unwrap();
    // The packet of a peer that steps with the other and says nothing: its inputs are final
    // through its tick, so the other steps on its predictions.
    let quiet = |tick: u64| {
        Message::To {
            seat: 0,
            packet: PeerPacket {
                tick,
                final_tick: tick,
                clock: 0,
                seen: Some(tick),
                held: false,
                paced: false,
                frame: 0,
                waited: 0,
                ack: tick,
                inputs: Vec::new(),
                confirmed: None,
            },
        }
        .encode()
        .unwrap()
    };
    // A packet with what a hostile peer would put in it, to seat 0 or to no seat.
    let hostile = |tick: u64, inputs: Value, to: u8| {
        let packet: PeerPacket = serde_json::from_value(json!({
            "tick": tick, "final_tick": tick, "ack": tick, "inputs": inputs, "confirmed": null
        }))
        .unwrap();
        Message::To { seat: to, packet }.encode().unwrap()
    };
    let record = |tick: u64, who: EntityId| json!([{"tick": tick, "records": [{"entity": who.0, "input": {}}]}]);
    let mut hostile_frames = vec![
        vec![0xff, 0x00, 0x7f, 0x80, 0x01],
        br#"{"type": "nope", "x": 1}"#.to_vec(),
        hostile(1_000_000, json!([]), 0),
        // The two records need the other's tick: made when they are sent.
        Vec::new(),
        Vec::new(),
        hostile(20, json!([]), 7),
        vec![b' '; MAX_PACKET_BYTES + 1],
        br#"{"type": "to", "seat": 0, "packet": {"tick""#.to_vec(),
        Message::Hello {
            engine: engine(),
            fingerprint: fingerprint(&world),
            seat: 1,
            peers: 3,
            input_delay_ticks: 2,
            entities: Some(vec![ben]),
            name: "rogue".into(),
        }
        .encode()
        .unwrap(),
    ];
    let mut said = Vec::new();
    let mut sent = 0;
    for now in 1..=300 {
        for event in relay.pump(now) {
            said.push(format!("now {now}: {}", event.line()));
        }
        // Once the session runs, one hostile frame a frame between the quiet packets: the
        // rogue says it stepped to the other's tick, so the other goes on stepping.
        if a.peer.running() && sent < hostile_frames.len() {
            let tick = a.tick();
            let _ = rogue.send(now, quiet(tick));
            if sent == 0 {
                hostile_frames[3] = hostile(tick, record(tick, ana), 0);
                hostile_frames[4] = hostile(tick, record(tick + 1000, ben), 0);
            }
            let _ = rogue.send(now, hostile_frames[sent].clone());
            sent += 1;
        }
        a.frame(now);
        let _ = rogue.receive(now);
        std::thread::sleep(std::time::Duration::from_millis(1));
        if sent == hostile_frames.len() && a.tick() >= 40 {
            break;
        }
    }
    assert_eq!(
        sent,
        hostile_frames.len(),
        "the session did not start; {said:?}"
    );
    // The other peer: never a panic, never an end, what was forwarded counted, and the
    // rogue's seat told left once the relay refused it.
    let state = a.state();
    assert_eq!(state["phase"], "running", "{state}");
    assert!(a.peer.ended().is_none(), "{state}");
    a.refused_nothing("a");
    assert!(
        state["bad_packets"].as_u64().unwrap() >= 3,
        "the peer counted what the rogue sent: {state}"
    );
    assert!(state["desync"].is_null(), "{state}");
    let links = state["links"].as_array().unwrap();
    let rogue_link = links
        .iter()
        .find(|link| link["seat"] == 1)
        .expect("the rogue's link");
    assert_eq!(rogue_link["left"], true, "{state}");
    assert!(a.tick() >= 40, "{state}");
    // The relay: the frames that were no message or out of turn counted, the connection
    // refused with its sentence, the packet to no seat undeliverable.
    let relay_state = relay.state_json();
    assert!(
        relay_state["bad_packets"].as_u64().unwrap() >= 3,
        "{relay_state}"
    );
    assert_eq!(relay_state["refused"], 1, "{relay_state}");
    assert!(
        relay_state["undeliverable"].as_u64().unwrap() >= 1,
        "{relay_state}"
    );
    assert!(
        said.iter().any(|line| line.contains("said it twice")),
        "{said:?}"
    );
}

#[test]
fn a_peer_whose_relay_is_a_server_is_told_so_and_ends() {
    // A server (`serve --net`) is not a relay: it says nothing to a hello, and the peer ends
    // with a sentence that names the way to join a server instead.
    let world = walkers();
    let mut serving = gamecraft_net::Serving::bind("127.0.0.1:0", 0, &world).unwrap();
    let mut session = playing(&world);
    session
        .open_rollback(settings(), Some(vec![entity(&world, "ana")]))
        .unwrap();
    let mut peer =
        PeerSession::connect(&serving.url(), settings(), 0, None, "ana", &world, 1).unwrap();
    let mut events = Vec::new();
    for now in 1..=gamecraft_net::HELLO_WAIT_TICKS + 2 {
        let _ = serving.before_tick(now, &mut session);
        events.extend(peer.before_tick(now, &mut session));
    }
    let ended = peer.ended().expect("the peer ended");
    assert!(
        ended.contains("serve --relay") || ended.contains("closed the connection"),
        "{ended}"
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, PeerEvent::Failed(_))
                || matches!(event, PeerEvent::Refused(_))),
        "{events:?}"
    );
}
