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
    let world = walkers();
    let mut relay = Relay::bind("127.0.0.1:0", 3).unwrap();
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
    let mut relay = Relay::bind("127.0.0.1:0", 3).unwrap();
    // The session starts twenty frames after the first hello with whoever is left: the
    // one peer that is right.
    relay.start_wait(20);
    let mut a = End::connect(&relay, &world, 0, "ana", 1);
    let mut stranger = End::connect(&relay, &other, 1, "ben", 2);
    let mut taken = End::connect(&relay, &world, 0, "cyd", 3);
    // A connection whose first frame is not a message.
    let mut noise = SocketLink::connect(&relay.url(), 4).unwrap();
    let _ = noise.send(1, vec![0xff, 0x00, 0x7f, 0x80, 0x01]);
    let mut said = Vec::new();
    // The frames cross real sockets: every tick gives them a moment to arrive.
    for now in 1..=400 {
        for event in relay.pump(now) {
            said.push(event.line());
        }
        for end in [&mut a, &mut stranger, &mut taken] {
            end.frame(now);
        }
        let _ = noise.receive(now);
        std::thread::sleep(std::time::Duration::from_millis(1));
        if stranger.ended_refused() && taken.ended_refused() && a.tick() >= 10 {
            break;
        }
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
    assert_eq!(state["refused"], 3, "{state}");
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
