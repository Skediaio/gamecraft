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
use gamecraft_engine::rollback::{RollbackSettings, TickInputs};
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

/// [`walkers`] with a fourth character, for a session of four seats.
fn walkers_four() -> World {
    let mut world = walkers();
    world
        .add_entity(EntityDraft {
            name: "dee".into(),
            position: [78.0, 0.0, 60.0],
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap();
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
    /// Gives no input: its character stands on the record it has (a holder that holds one
    /// input until everything of it is acknowledged, so its last word carries no record).
    still: bool,
    /// The tick the session of this test ends on: a peer steps nothing from it on.
    end: u64,
}

impl End {
    fn ended_refused(&self) -> bool {
        matches!(self.peer.phase(), Phase::Refused(_))
    }

    /// The relay welcomed this peer once ([`welcomed`]).
    fn was_welcomed(&self) -> bool {
        self.events
            .iter()
            .any(|event| matches!(event, PeerEvent::Welcomed { .. }))
    }
}

impl End {
    fn connect(relay: &Relay, world: &World, seat: u8, own: &str, seed: u64) -> End {
        End::connect_in(relay, world, seat, own, seed, settings(), 0)
    }

    /// [`End::connect`] in a session of `settings` (`peers`), for one of more than three,
    /// with the token of the seat's holder when it comes back (0: a new peer).
    fn connect_in(
        relay: &Relay,
        world: &World,
        seat: u8,
        own: &str,
        seed: u64,
        settings: RollbackSettings,
        token: u64,
    ) -> End {
        let own = entity(world, own);
        let mut session = playing(world);
        if seat == 0 {
            session.open_rollback(settings, Some(vec![own])).unwrap();
        } else {
            session
                .join_rollback(settings, usize::from(seat), Some(vec![own]))
                .unwrap();
        }
        let peer = PeerSession::connect(
            &relay.url(),
            settings,
            seat,
            Some(vec![own]),
            &format!("peer{seat}"),
            world,
            seed,
            token,
        )
        .unwrap();
        End {
            peer,
            session,
            own,
            yaw: f64::from(seat) * 90.0,
            events: Vec::new(),
            errors: Vec::new(),
            still: false,
            end: end_ticks(),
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
            let plays = rollback.is_some_and(|rollback| rollback.plays_now());
            let ticks = if waiting || at >= self.end {
                0
            } else {
                1 + catch_up
            };
            // A holder that a joined peer did not hear yet gives no input (it lets go): as
            // a host that reads `plays_now` does.
            if ticks == 1 && plays && !self.still {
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
        // An error of `after_tick` is an error of the end: a packet that cannot be sent is a
        // fault the test must see (until 2026-12-29 it was swallowed here, and a peer whose
        // packet grew over the frame cap sent nothing to that seat for ever, in every test).
        if let Err(error) = self.peer.after_tick(now, &mut self.session) {
            self.errors
                .push(format!("after_tick at tick {}: {error}", self.tick()));
        }
    }

    fn refused_nothing(&self, who: &str) {
        assert!(self.errors.is_empty(), "{who}: {:?}", self.errors);
    }

    fn tick(&self) -> u64 {
        self.session.live().map_or(0, |sim| sim.tick())
    }

    fn state(&self) -> Value {
        self.peer.state_json(&self.session)
    }
}

/// What a three-peers case tries: where the joiner joins, how long the session runs, whether
/// `a` holds its key for two hundred ticks around the join, and who leaves two hundred ticks
/// after it (`a` serves the joiner its log).
#[derive(Clone, Copy, PartialEq)]
enum Leaves {
    Nobody,
    /// The server of the log: the relay must ask another, and the joiner take the serving
    /// anew.
    Server,
    /// A survivor that does not serve: its leaving must not start the serving anew (the
    /// chunks under way are the joiner's serving, and a new one beside them is out of order).
    Other,
    /// The last one: nobody is left to ask, and the joiner hears why.
    All,
}

#[derive(Clone, Copy)]
struct Case {
    join_at: u64,
    end: u64,
    hold: bool,
    leaves: Leaves,
}

/// Three peers at a relay over sockets, with a late joiner: every tick the joiner confirms
/// is compared with a survivor's hash of it at once (a ring holds sixty ticks, and a parting
/// found at the end is seen sixty ticks late at most); all end on one hash at the end tick.
fn three_peers_case(case: Case) {
    let Case {
        join_at,
        end: end_ticks,
        hold,
        leaves,
    } = case;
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
    // sockets' threads take their own time).
    relay.start_wait(u64::MAX);
    let mut a = End::connect(&relay, &world, 0, "ana", 1);
    let mut b = End::connect(&relay, &world, 1, "ben", 2);
    a.end = end_ticks;
    b.end = end_ticks;
    assert_eq!(a.peer.phase().name(), "connecting");
    let mut said: Vec<String> = Vec::new();
    let mut late: Option<End> = None;
    let mut trace = Vec::new();
    let mut now = 0;
    // Both are seated BEFORE `now` runs: the relay's clock is the `now` it is pumped with,
    // and a peer that connects gives up after `HELLO_WAIT_TICKS` (300) of it. On a loaded
    // machine the connection's thread took longer than that to bring the hello, and the
    // peer ended refused or failed before the session began (2026-12-29: this whole file
    // under load, 2 of 60). `now` stays frozen until the relay said both are seated,
    // bounded by wall time; then it runs, as in the hostile-frames test below.
    let seated_by = std::time::Instant::now();
    while !(said.iter().any(|line| line.contains("(`peer0`) is seated"))
        && said.iter().any(|line| line.contains("(`peer1`) is seated")))
    {
        std::thread::sleep(std::time::Duration::from_millis(1));
        // Each says its hello at its first frame; connecting, they step nothing.
        a.frame(now);
        b.frame(now);
        for event in relay.pump(now) {
            said.push(format!("now {now}: {}", event.line()));
        }
        assert!(
            seated_by.elapsed() < std::time::Duration::from_secs(30),
            "both were not seated: a ended {:?}, b ended {:?}; relay said: {said:#?}",
            a.peer.ended(),
            b.peer.ended()
        );
    }
    let mut compared_to = 0;
    let mut first_parted: Option<u64> = None;
    let mut a_left_at: Option<u64> = None;
    let mut b_left_at: Option<u64> = None;
    let confirmed = |end: &End| {
        end.state()["confirmed_tick"]
            .as_u64()
            .is_some_and(|tick| tick >= end_ticks)
    };
    loop {
        now += 1;
        // The frames cross real sockets: every tick gives them a moment to arrive.
        std::thread::sleep(std::time::Duration::from_millis(1));
        if *a.peer.phase() == Phase::Waiting && *b.peer.phase() == Phase::Waiting {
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
        // The joiner comes once the survivors played `join_at` ticks.
        if late.is_none() && a.tick() >= join_at {
            let mut c = End::connect(&relay, &world, 2, "cyd", 3);
            c.end = end_ticks;
            // Its hello has the same patience: welcomed with `now` frozen, as the first
            // peers are seated (bounded by wall time), before the clock runs on.
            assert!(
                welcomed(now, &mut now, &mut relay, &mut c, &mut said),
                "the late joiner was not welcomed: ended {:?}, its events {:?}; relay said: \
                 {said:#?}",
                c.peer.ended(),
                c.events
                    .iter()
                    .map(|event| event.line())
                    .collect::<Vec<_>>()
            );
            late = Some(c);
        }
        // A held key: `a` gives no new input for two hundred ticks around the join, so its
        // character walks on the stored record, on every peer alike.
        if hold {
            a.still = a.tick() >= join_at && a.tick() < join_at + 200;
        }
        // Who leaves, two hundred ticks after the join.
        let leaving_at = join_at + 200;
        if matches!(leaves, Leaves::Server | Leaves::All)
            && a_left_at.is_none()
            && a.tick() >= leaving_at
        {
            a.peer.leave();
            a_left_at = Some(now);
        }
        if leaves == Leaves::Other && b_left_at.is_none() && a.tick() >= leaving_at {
            b.peer.leave();
            b_left_at = Some(now);
        }
        if leaves == Leaves::All && b_left_at.is_none() && a_left_at.is_some() {
            b.peer.leave();
            b_left_at = Some(now);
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
        // Only ticks both confirmed: a tick one of them merely stepped may still be rolled
        // back. Compared with a survivor that is still there.
        if let Some(c) = late.as_mut() {
            let other = if a_left_at.is_none() { &a } else { &b };
            let confirmed = c.state()["confirmed_tick"]
                .as_u64()
                .unwrap_or(0)
                .min(other.state()["confirmed_tick"].as_u64().unwrap_or(0));
            while compared_to < confirmed {
                compared_to += 1;
                let (mine, theirs) = (
                    c.session
                        .rollback()
                        .and_then(|r| r.hash_of_tick(compared_to)),
                    other
                        .session
                        .rollback()
                        .and_then(|r| r.hash_of_tick(compared_to)),
                );
                if let (Some(mine), Some(theirs)) = (mine, theirs)
                    && mine != theirs
                    && first_parted.is_none()
                {
                    first_parted = Some(compared_to);
                }
            }
        }
        let failed = !a.errors.is_empty()
            || !b.errors.is_empty()
            || late.as_ref().is_some_and(|late| !late.errors.is_empty())
            || first_parted.is_some();
        // The last one left: the joiner hears why and ends; that ends the case.
        let joiner_ended = leaves == Leaves::All
            && late
                .as_ref()
                .is_some_and(|late| late.peer.ended().is_some());
        let done = late.as_ref().is_some_and(|late| {
            confirmed(late)
                && (a_left_at.is_some() || confirmed(&a))
                && (b_left_at.is_some() || confirmed(&b))
        });
        if failed || joiner_ended || done {
            break;
        }
        let limit = join_at + end_ticks + 1200;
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
    c.refused_nothing("c");
    // The last one left: nobody is left to ask, and the joiner is told so in a sentence.
    if leaves == Leaves::All {
        let ended = c
            .peer
            .ended()
            .expect("the joiner was told why it gets nowhere");
        assert!(
            ended.contains("no peer that holds the session's log is left"),
            "{ended}; relay said: {said:#?}"
        );
        assert!(
            said.iter()
                .any(|line| line.contains("Peer 2 was refused: no peer that holds")),
            "{said:#?}"
        );
        return;
    }
    // Compared at the end tick, which every peer there confirmed: the tick each stands on
    // now may differ by one (a host that caught up stepped further), and the hash of "now"
    // is not what the test asserts.
    let a_there = a_left_at.is_none();
    let b_there = b_left_at.is_none();
    let hash_c = Again::hash_at_end(&mut c, end_ticks);
    let survivor = if a_there { &mut a } else { &mut b };
    let hash_s = Again::hash_at_end(survivor, end_ticks);
    assert_eq!(
        hash_s,
        hash_c,
        "the late joiner ended on another hash; parted as it confirmed at {first_parted:?}; \
         survivor {:?} c {:?}; relay said: {said:#?}",
        survivor.state(),
        c.state()
    );
    assert!(
        first_parted.is_none(),
        "the late joiner parted from a survivor as it confirmed, at {first_parted:?}; errors a {:?} \
         b {:?} c {:?}; c's state {:?}",
        a.errors,
        b.errors,
        c.errors,
        c.state()
    );
    let peers_at_end: [(&str, &End); 3] = [("a", &a), ("b", &b), ("c", &c)];
    for (who, end) in peers_at_end.into_iter().filter(|(who, _)| match *who {
        "a" => a_there,
        "b" => b_there,
        _ => true,
    }) {
        // Confirmed the end tick, and at it or a tick further: a host steps on until the
        // loop sees every peer confirmed, and under load one frame more is a tick more.
        assert!(
            end.tick() >= end_ticks,
            "{who} stands at {} before the end tick",
            end.tick()
        );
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
        assert!(
            state["confirmed_tick"]
                .as_u64()
                .is_some_and(|confirmed| confirmed >= end_ticks),
            "{who}: {state}"
        );
        assert_eq!(state["relay"]["bad_frames"], 0, "{who}: {state}");
    }
    // The joiner replayed the confirmed ticks to its head, and stepped the ticks it was
    // behind after them without input. The head is the tick the host confirmed as the last
    // chunk went out: it moves on while the log is served (eight kilobytes a frame), so it
    // lies above the join on a long session, and never below it. Until 2026-12-29 it was
    // fixed when the serving began, and a joiner after 1500 ticks landed hundreds of ticks
    // behind the others, past what they still kept.
    let caught_up = c.state()["catch_up_ticks"].as_u64().unwrap();
    assert!(
        (join_at..=join_at + 1200).contains(&c.peer.start_tick()),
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
    if a_there {
        assert!(
            a.events
                .iter()
                .any(|event| matches!(event, PeerEvent::Joined { seat: 2 })),
            "{:?}",
            a.events
        );
    }
    assert!(
        c.events
            .iter()
            .any(|event| matches!(event, PeerEvent::CaughtUp { .. })),
        "{:?}",
        c.events
    );
    assert_eq!(relay.stats().refused, 0, "{said:#?}");
    let state = relay.state_json();
    let present = state["peers"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|peer| peer["state"] == "present")
        .count();
    assert_eq!(
        present,
        usize::from(a_there) + usize::from(b_there) + 1,
        "{state}"
    );
    assert!(state["forwarded"].as_u64().unwrap() > 300, "{state}");
    assert_eq!(state["unsaid"], 0, "{state}");
    // Asked once, and once more only when the server of the log left before the joiner's
    // last chunk went by: the relay says each asking.
    let askings = said
        .iter()
        .filter(|line| line.contains("is asked for the records peer 2 replays"))
        .count() as u64;
    assert_eq!(state["snapshots_asked"], askings, "{state}");
    let askings_wanted = match leaves {
        // The server left two hundred ticks after the join: served to the end by then on a
        // short session (one asking), still being served on a long one (asked again).
        Leaves::Server => 1 + u64::from(join_at >= 1500),
        Leaves::Other | Leaves::Nobody | Leaves::All => 1,
    };
    assert_eq!(askings, askings_wanted, "{said:#?}");
}

/// The joiner comes after sixty ticks, plays on to three hundred: the relay's newcomer test
/// as it always ran.
#[test]
fn three_peers_meet_at_a_relay_over_sockets_and_end_on_one_hash_with_a_late_joiner() {
    three_peers_case(Case {
        join_at: 60,
        end: 300,
        hold: false,
        leaves: Leaves::Nobody,
    });
}

/// The same, joined after 600, 1500 and 3600 ticks of play, nine hundred on: the served
/// log's head moves on while it is served, so the joiner lands on the present, never past
/// what the others still kept (until 2026-12-29 every join after 1500 stood still in a
/// circle).
#[test]
fn a_late_joiner_after_six_hundred_ticks_ends_with_the_others_on_one_hash() {
    three_peers_case(Case {
        join_at: 600,
        end: 1500,
        hold: false,
        leaves: Leaves::Nobody,
    });
}

#[test]
fn a_late_joiner_after_fifteen_hundred_ticks_ends_with_the_others_on_one_hash() {
    three_peers_case(Case {
        join_at: 1500,
        end: 2400,
        hold: false,
        leaves: Leaves::Nobody,
    });
}

#[test]
fn a_late_joiner_after_thirty_six_hundred_ticks_ends_with_the_others_on_one_hash() {
    three_peers_case(Case {
        join_at: 3600,
        end: 4500,
        hold: false,
        leaves: Leaves::Nobody,
    });
}

/// A key held for two hundred ticks around the join, the holder staying: its character walks
/// on the stored record, on the joiner as on the others.
#[test]
fn a_newcomer_beside_a_held_key_ends_with_the_others_on_one_hash() {
    three_peers_case(Case {
        join_at: 600,
        end: 1500,
        hold: true,
        leaves: Leaves::Nobody,
    });
}

/// The same with the holder leaving two hundred ticks after the join: its word carries the
/// record, and the others let the character go on the same tick.
#[test]
fn a_newcomer_beside_a_held_key_whose_holder_leaves_ends_with_the_others_on_one_hash() {
    three_peers_case(Case {
        join_at: 600,
        end: 1500,
        hold: true,
        leaves: Leaves::Server,
    });
}

/// The server of the joiner's log leaves while it is served (a long session: the serving
/// takes longer than the two hundred ticks): the relay asks another, and the joiner takes
/// the serving anew from the first tick. Until 2026-12-29 it stood in `CatchingUp` for ever.
#[test]
fn the_server_of_the_log_leaves_mid_serving_and_another_serves_the_joiner() {
    three_peers_case(Case {
        join_at: 3600,
        end: 4500,
        hold: false,
        leaves: Leaves::Server,
    });
}

/// A survivor that does not serve leaves mid-serving: the chunks under way stay in order,
/// nobody is asked again, and the joiner comes through.
#[test]
fn a_survivor_that_does_not_serve_leaves_mid_serving_and_the_joiner_comes_through() {
    three_peers_case(Case {
        join_at: 3600,
        end: 4500,
        hold: false,
        leaves: Leaves::Other,
    });
}

/// The last one leaves while the joiner is served: nobody is left to ask, and the joiner
/// is refused with the hello's sentence, not left in silence.
#[test]
fn the_last_peer_leaves_mid_serving_and_the_joiner_hears_why() {
    three_peers_case(Case {
        join_at: 3600,
        end: 4500,
        hold: false,
        leaves: Leaves::All,
    });
}

/// A newcomer beside two seats that left while they moved (the review's case of 2026-12-29):
/// the welcome carries both words, each of up to 128 ticks, more than a frame. Their records
/// go as parts before the welcome; the newcomer puts them back, hears both leavings, is
/// served by the one that stayed, and ends on its hash. Until then the relay sent the welcome
/// as an empty frame, and the newcomer stood in `CatchingUp` for ever.
#[test]
fn a_newcomer_beside_two_seats_that_left_while_moving_is_welcomed_and_plays_on() {
    let world = walkers_four();
    let four = RollbackSettings {
        peers: 4,
        input_delay_ticks: 2,
        ..RollbackSettings::default()
    };
    let mut relay = Relay::bind("127.0.0.1:0", 4, &world).unwrap();
    relay.start_wait(u64::MAX);
    let mut a = End::connect_in(&relay, &world, 0, "ana", 1, four, 0);
    let mut b = End::connect_in(&relay, &world, 1, "ben", 2, four, 0);
    let mut d = End::connect_in(&relay, &world, 3, "dee", 4, four, 0);
    a.end = 700;
    b.end = 700;
    d.end = 700;
    let mut said = Vec::new();
    let mut relay_now = 0;
    let mut now = 0;
    for end in [&mut a, &mut b, &mut d] {
        assert!(
            welcomed(now, &mut relay_now, &mut relay, end, &mut said),
            "a first peer was not welcomed: {:#?}",
            said
        );
    }
    relay.start_wait(0);
    settle(
        now,
        &mut relay_now,
        &mut relay,
        &mut [&mut a, &mut b, &mut d],
        &mut said,
    );
    // They move for a while, and two of them leave while moving: their words are full.
    play_until(
        &mut now,
        &mut relay_now,
        &mut relay,
        &mut [&mut a, &mut b, &mut d],
        &mut said,
        200,
    );
    b.peer.leave();
    a.peer.leave();
    // The two that left step no tick any more; the one that stayed plays on.
    for _ in 0..120 {
        now += 1;
        relay_now += 1;
        std::thread::sleep(std::time::Duration::from_millis(1));
        for event in relay.pump(relay_now) {
            said.push(format!("now {now}: {}", event.line()));
        }
        for end in [&mut a, &mut b, &mut d] {
            end.frame(now);
        }
    }
    // The newcomer on seat 2, served by the one that stayed: welcomed, with both words in
    // parts before the welcome, and it ends on the server's hash.
    let mut c = End::connect_in(&relay, &world, 2, "cyd", 3, four, 0);
    c.end = 700;
    assert!(
        welcomed(now, &mut relay_now, &mut relay, &mut c, &mut said),
        "the newcomer beside two empty seats was not welcomed: {:#?}",
        said
    );
    let facts = |end: &End| {
        let state = end.state();
        format!(
            "seat {} tick {} confirmed {:?} phase {:?} waiting {:?} links {:?}",
            state["seat"],
            end.tick(),
            state["confirmed_tick"],
            end.peer.phase().name(),
            state["waiting"],
            state["links"]
                .as_array()
                .unwrap()
                .iter()
                .map(|link| format!("{}:{:?}/{:?}", link["seat"], link["joined"], link["left"]))
                .collect::<Vec<_>>()
        )
    };
    let mut compared_to = 0;
    let mut first_parted: Option<u64> = None;
    loop {
        now += 1;
        relay_now += 1;
        std::thread::sleep(std::time::Duration::from_millis(1));
        for event in relay.pump(relay_now) {
            said.push(format!("now {now}: {}", event.line()));
        }
        c.frame(now);
        d.frame(now);
        let confirmed = c.state()["confirmed_tick"]
            .as_u64()
            .unwrap_or(0)
            .min(d.state()["confirmed_tick"].as_u64().unwrap_or(0));
        while compared_to < confirmed {
            compared_to += 1;
            let (mine, theirs) = (
                c.session
                    .rollback()
                    .and_then(|r| r.hash_of_tick(compared_to)),
                d.session
                    .rollback()
                    .and_then(|r| r.hash_of_tick(compared_to)),
            );
            if let (Some(mine), Some(theirs)) = (mine, theirs)
                && mine != theirs
                && first_parted.is_none()
            {
                first_parted = Some(compared_to);
            }
        }
        if c.errors.is_empty() && d.errors.is_empty() && first_parted.is_none() && confirmed >= 700
        {
            break;
        }
        assert!(
            now < 4000,
            "the session did not end; c {}; d {}",
            facts(&c),
            facts(&d)
        );
    }
    c.refused_nothing("c");
    d.refused_nothing("d");
    assert!(
        c.events
            .iter()
            .any(|event| matches!(event, PeerEvent::CaughtUp { .. })),
        "{}; {:?}; relay said: {said:#?}",
        facts(&c),
        c.events
    );
    assert!(
        first_parted.is_none(),
        "parted at {first_parted:?}: c {} d {}",
        facts(&c),
        facts(&d)
    );
    let hash_c = Again::hash_at_end(&mut c, 700);
    let hash_d = Again::hash_at_end(&mut d, 700);
    assert_eq!(hash_c, hash_d, "c {} d {}", facts(&c), facts(&d));
    for (who, end) in [("c", &c), ("d", &d)] {
        let state = end.state();
        assert_eq!(state["relay"]["bad_frames"], 0, "{who}: {state}");
        let links = state["links"].as_array().unwrap().clone();
        for link in &links {
            let seat = link["seat"].as_u64().unwrap();
            if seat == 0 || seat == 1 {
                assert_eq!(
                    link["left"],
                    Value::Bool(true),
                    "{who}: seat {seat}: {link}"
                );
            }
        }
    }
    let relay_state = relay.state_json();
    assert_eq!(relay_state["unsaid"], 0, "{relay_state}");
    assert_eq!(relay_state["refused"], 0, "{relay_state}");
    assert_eq!(relay_state["bad_packets"], 0, "{relay_state}");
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
    // The relay's clock is the `now` it is pumped with, and a peer that connects gives up
    // after `HELLO_WAIT_TICKS` (300) of it: `now` stands still until the relay said each
    // connecting peer is seated or refused (bounded by wall time), and runs only where the
    // test needs it to, as `three_peers_case` and the hostile-frames test below do. Until
    // 2026-12-29 it ran from the first round, and under load a peer's hello came after its
    // patience (2026-12-29: the whole file under load, 2 of 60).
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
    }
    let mut stranger = End::connect(&relay, &other, 1, "ben", 2);
    let mut taken = End::connect(&relay, &world, 0, "cyd", 3);
    // A connection whose first frame is not a message.
    let mut noise = SocketLink::connect(&relay.url(), 4).unwrap();
    let _ = noise.send(now, vec![0xff, 0x00, 0x7f, 0x80, 0x01]);
    // The two are refused, with `now` still: their patience is not what is tested. The frames
    // cross real sockets: every round gives them a moment to arrive. The test waits on the
    // facts and gives up after thirty seconds of wall time (on a slow, loaded runner a tick
    // takes longer: CI run 50486896804, 2026-12-19), saying where each stands.
    while !(stranger.ended_refused() && taken.ended_refused()) {
        assert!(
            std::time::Instant::now() < deadline,
            "not refused within 30 s: a {}, stranger {}, taken {}; relay said {said:#?}",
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
    }
    // Then the clock runs: twenty ticks after the first hello the session starts with the
    // one peer that is right, and it steps.
    while a.tick() < 10 {
        assert!(
            std::time::Instant::now() < deadline,
            "the right peer did not play within 30 s: {}; relay said {said:#?}",
            a.state()
        );
        for event in relay.pump(now) {
            said.push(event.line());
        }
        a.frame(now);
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
                token: 0,
                protocol: gamecraft_net::PROTOCOL_VERSION,
            }
            .encode()
            .unwrap(),
        )
        .unwrap();
    // Bounded by wall time, not by a count of loops: on a loaded runner the relay's accept
    // and the rogue's hello cross later than a hundred loops of a millisecond (CI run of
    // 2026-12-29: the rogue still pending, and "it left before its hello" for another).
    // The noise connection's bytes are read by the relay's thread in its own time: the wait
    // is for the rogue's end AND for the fourth refusal, not for the rogue's end alone
    // (until 2026-12-29 the count was read one thread too early, one run in thirty under
    // load).
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while std::time::Instant::now() < deadline {
        for event in relay.pump(now) {
            said.push(event.line());
        }
        // The end of the connection is seen once its last frame is taken.
        let _ = rogue.receive(now);
        if rogue.closed()
            && relay.state_json()["refused"]
                .as_u64()
                .is_some_and(|refused| refused >= 4)
        {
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
    // `now` stands still until the stranger is refused or welcomed: its patience is not what
    // is tested, and under load the card that refuses it came after the 300 ticks of it
    // (2026-12-29). It runs only where the test needs it: the start wait after the world's
    // peer's hello, and that peer's ticks.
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
                token: 0,
                protocol: gamecraft_net::PROTOCOL_VERSION,
            }
            .encode()
            .unwrap(),
        )
        .unwrap();
    // Bounded by wall time, not by a count of loops: on a loaded runner the relay's accept
    // and the rogue's hello cross later than a hundred loops of a millisecond (CI run of
    // 2026-12-29: the rogue still pending, and "it left before its hello" for another).
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while std::time::Instant::now() < deadline {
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
    assert!(
        welcomed(now, &mut now, &mut relay, &mut a, &mut said),
        "the world's peer was refused or ended before its welcome: {}; relay said {said:#?}",
        a.state()
    );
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
                token: 0,
                protocol: gamecraft_net::PROTOCOL_VERSION,
            }
            .encode()
            .unwrap(),
        )
        .unwrap();
    let mut a = End::connect(&relay, &world, 0, "ana", 1);
    // Both are seated BEFORE the start, and the relay's clock is the `now` it is pumped
    // with: `now` stays frozen until the relay said both are seated (bounded by wall time),
    // so neither can be the late one under load (the start wait counts from the first
    // hello: until 2026-12-29 the rogue was connected after `a`, and seated after the
    // start one run in thirty; a late joiner that never says Ready is told to nobody, and
    // its packets rightly count nowhere).
    let mut said: Vec<String> = Vec::new();
    let seated_by = std::time::Instant::now();
    let mut now = 0;
    while !(said.iter().any(|line| line.contains("(`rogue`) is seated"))
        && said.iter().any(|line| line.contains("(`peer0`) is seated")))
    {
        std::thread::sleep(std::time::Duration::from_millis(1));
        // `a` says its hello at its first tick; it is connecting, so it steps nothing.
        a.frame(now);
        for event in relay.pump(now) {
            said.push(format!("now {now}: {}", event.line()));
        }
        assert!(
            seated_by.elapsed() < std::time::Duration::from_secs(20),
            "both were not seated: {said:#?}"
        );
    }
    // The packet of a peer that steps with the other and says nothing: its inputs are final
    // through its tick, so the other steps on its predictions.
    let quiet = |tick: u64| {
        Message::To {
            seat: 0,
            packet: PeerPacket {
                tick,
                epoch: 1,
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
                holders: 2,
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
            token: 0,
            protocol: gamecraft_net::PROTOCOL_VERSION,
        }
        .encode()
        .unwrap(),
    ];
    let mut sent = 0;
    // Bounded by waiting without progress, not by a count of rounds: a round is a
    // millisecond, and on a loaded machine the relay's reader may be starved for longer
    // than three hundred of them, so the rounds ran out before the session began
    // (2026-12-29). Ten seconds without the count sent or `a`'s tick moving, sixty in all.
    let whole = std::time::Instant::now();
    let mut since = std::time::Instant::now();
    let mut before = (sent, a.tick());
    loop {
        now += 1;
        assert!(
            whole.elapsed() < std::time::Duration::from_secs(60),
            "the rounds went on for 60 s with {} of {} hostile frames sent and `a` at tick \
             {}; relay said: {said:#?}",
            sent,
            hostile_frames.len(),
            a.tick()
        );
        for event in relay.pump(now) {
            said.push(format!("now {now}: {}", event.line()));
        }
        // Once the session runs and the relay seated the rogue (under load its hello is read
        // after `a` runs; a `To` of a connection still pending is taken for a second hello,
        // and the relay refuses it before one hostile frame came through), one hostile frame
        // a frame between the quiet packets: the rogue says it stepped to the other's tick,
        // so the other goes on stepping.
        let rogue_seated = said.iter().any(|line| line.contains("(`rogue`) is seated"));
        if a.peer.running() && rogue_seated && sent < hostile_frames.len() {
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
        let seen = (sent, a.tick());
        if seen != before {
            before = seen;
            since = std::time::Instant::now();
        } else if since.elapsed() > std::time::Duration::from_secs(10) {
            panic!(
                "nothing progressed for 10 s: {} of {} hostile frames sent, `a` at tick {}; \
                 a in phase {}, waits for {:?}, its links {:?}, holders {}, its errors {:?}, \
                 sim tick {:?}, plays {:?}, pacing {:?}, its events {:?}; relay said: {said:#?}",
                sent,
                hostile_frames.len(),
                a.tick(),
                a.peer.phase().name(),
                a.session.rollback().map(|r| r.waiting_for(a.tick() + 1)),
                a.state()["links"],
                a.state()["holders"],
                a.errors,
                a.session.live().map(|sim| sim.tick()),
                a.session.rollback().map(|r| r.plays_now()),
                a.state()["pacing_for"],
                a.events
                    .iter()
                    .map(|event| event.line())
                    .collect::<Vec<_>>(),
            );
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
        "the peer counted what the rogue sent: {state}; relay said {said:#?}"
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
        PeerSession::connect(&serving.url(), settings(), 0, None, "ana", &world, 1, 0).unwrap();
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

/// Waits until what was sent over the sockets has arrived, by counts (as `relay_dig` does):
/// the relay has read every frame the peers wrote, and every peer every frame the relay wrote
/// it. The relay is pumped on a clock of its own; the peers' tick stands while they wait. The
/// limit is of waiting without progress.
fn settle(
    now: u64,
    relay_now: &mut u64,
    relay: &mut Relay,
    ends: &mut [&mut End],
    said: &mut Vec<String>,
) {
    let whole = std::time::Instant::now();
    let mut started = std::time::Instant::now();
    let mut before = String::new();
    loop {
        // The session's bound: nothing goes on for this long, counted or not.
        if whole.elapsed() > std::time::Duration::from_secs(60) {
            panic!(
                "the frames kept coming for 60 s: the relay read {} and sent {}, the peers read \
                 {}; relay: {}",
                relay.counters().packets_received,
                relay.counters().packets_sent,
                ends.iter()
                    .map(|end| end.peer.counters().packets_received)
                    .sum::<u64>(),
                relay.state_json()
            );
        }
        *relay_now += 1;
        for event in relay.pump(*relay_now) {
            said.push(format!("now {now}: {}", event.line()));
        }
        for end in ends.iter_mut() {
            end.events
                .extend(end.peer.before_tick(now, &mut end.session));
        }
        // An end the relay has absent counts no more: its frames are closed with it.
        let absent = |relay: &Relay, seat: u8| {
            relay.state_json()["peers"]
                .as_array()
                .and_then(|peers| peers.get(usize::from(seat)))
                .is_some_and(|peer| peer["state"] == "absent")
        };
        let live = |end: &End| !absent(relay, end.peer.seat());
        let sent_to_relay: u64 = ends
            .iter()
            .filter(|end| live(end))
            .map(|end| end.peer.counters().packets_sent)
            .sum();
        let read_by_relay = relay.counters().packets_received;
        let sent_by_relay = relay.counters().packets_sent;
        let read_by_peers: u64 = ends
            .iter()
            .filter(|end| live(end))
            .map(|end| end.peer.counters().packets_received)
            .sum();
        if read_by_relay == sent_to_relay && read_by_peers == sent_by_relay {
            break;
        }
        let now_seen = format!(
            "{read_by_relay}/{sent_to_relay} {read_by_peers}/{sent_by_relay} {:?}",
            ends.iter().map(|end| end.tick()).collect::<Vec<_>>()
        );
        if now_seen != before {
            before = now_seen;
            started = std::time::Instant::now();
        } else if started.elapsed() > std::time::Duration::from_secs(10) {
            panic!(
                "the frames did not arrive in 10 s without progress: the relay read \\
                 {read_by_relay} of {sent_to_relay}, the peers read {read_by_peers} of \\
                 {sent_by_relay} ({})",
                ends.iter()
                    .map(|end| {
                        format!(
                            "seat {}: sent {} read {} tick {}",
                            end.peer.seat(),
                            end.peer.counters().packets_sent,
                            end.peer.counters().packets_received,
                            end.tick()
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
        std::thread::sleep(std::time::Duration::from_micros(200));
    }
}

/// Waits, in wall time, for a newcomer's welcome: until `end` was welcomed, or was refused, or
/// failed. The peers' tick (`now`) and the relay's (`relay_now`) both stand still: a peer that
/// connects gives up after `HELLO_WAIT_TICKS` (300) of its own ticks, and in the game a tick is
/// a sixtieth of a second, so the welcome has five seconds to come. A loop that steps the tick
/// while the socket opens spends those 300 in a few milliseconds, before the machine's accept
/// thread has let the connection through: the peer is over at 300, and no bound on the loop's
/// rounds helps (the release's gate proof fell on it, 2026-12-28: one time in four hundred).
/// Here the socket is read and the relay pumped without a tick: `before_tick` at an unchanged
/// `now` reads what came and counts no patience, and `pump` at an unchanged `relay_now` takes
/// the connection in and reads the hello. Bounded by sixty seconds of wall time; a
/// millisecond between two polls.
///
/// Gives `true` once the peer was welcomed (also when it was welcomed and left again after).
/// A peer that was refused or failed ends the wait at once with `false`: the caller asserts
/// its sentence. When the bound comes first, it says the peer's events, its phase and what the
/// relay said.
fn welcomed(
    now: u64,
    relay_now: &mut u64,
    relay: &mut Relay,
    end: &mut End,
    said: &mut Vec<String>,
) -> bool {
    let whole = std::time::Instant::now();
    loop {
        if end.was_welcomed() {
            return true;
        }
        if end.ended_refused() || end.peer.ended().is_some() || *end.peer.phase() == Phase::Left {
            return false;
        }
        assert!(
            whole.elapsed() < std::time::Duration::from_secs(60),
            "the newcomer (seat {}) was not welcomed within 60 s of wall time: phase {}, \
             tick {}, its events {:?}; relay: {:#?}",
            end.peer.seat(),
            end.peer.phase().name(),
            end.tick(),
            end.events
                .iter()
                .map(|event| event.line())
                .collect::<Vec<_>>(),
            said
        );
        for event in relay.pump(*relay_now) {
            said.push(format!("now {now}: {}", event.line()));
        }
        end.events
            .extend(end.peer.before_tick(now, &mut end.session));
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}
/// A late joiner that caught up may serve the next one when nobody who was there from the
/// start is left: a session of four, two seats open; `a` and `b` start it, `c` joins late on
/// seat 2, `a` and `b` leave, and `d` joins late on seat 3, which nobody ever had, on the log
/// of `c`. Until 2026-12-27 the relay asked only a peer that was there from the start for the
/// log, and refused `d`.
#[test]
fn a_fourth_joins_on_the_log_of_a_peer_that_joined_late_once_the_originals_left() {
    let world = walkers_four();
    let four = RollbackSettings {
        peers: 4,
        input_delay_ticks: 2,
        ..RollbackSettings::default()
    };
    let mut relay = Relay::bind("127.0.0.1:0", 4, &world).unwrap();
    relay.faults(Profile {
        latency_ticks: 2,
        jitter_ticks: 1,
        loss_per_mille: 50,
        duplicate_per_mille: 10,
    });
    // The session starts once both peers said hello, with its two other seats open.
    relay.start_wait(u64::MAX);
    let mut a = End::connect_in(&relay, &world, 0, "ana", 1, four, 0);
    let mut b = End::connect_in(&relay, &world, 1, "ben", 2, four, 0);
    let mut said = Vec::new();
    let mut relay_now = 0;
    let mut now = 0;
    // Welcomed in wall time, no tick spent (`welcomed`): the loop below steps without sleeping,
    // and would spend both peers' patience of 300 ticks before the relay took the connections.
    for end in [&mut a, &mut b] {
        assert!(
            welcomed(now, &mut relay_now, &mut relay, end, &mut said),
            "a first peer was not welcomed: {:#?}",
            said
        );
    }
    let mut late: Option<End> = None;
    let mut fourth: Option<End> = None;
    let mut started_at: Option<u64> = None;
    let mut originals_left_at: Option<u64> = None;
    // The last loop in which a peer's tick moved: a session in which nobody steps any more is
    // stuck, and the test says who waits for whom.
    let mut progressed_at: u64 = 0;
    let mut ticks_then: Vec<u64> = Vec::new();
    let confirmed = |end: &End| {
        end.state()["confirmed_tick"]
            .as_u64()
            .is_some_and(|tick| tick >= end_ticks())
    };
    loop {
        now += 1;
        relay_now += 1;
        for event in relay.pump(relay_now) {
            said.push(format!("now {now}: {}", event.line()));
        }
        if started_at.is_none()
            && *a.peer.phase() == Phase::Waiting
            && *b.peer.phase() == Phase::Waiting
        {
            relay.start_wait(0);
        }
        // Once the relay has the originals absent, they are stepped and counted no more.
        let originals_gone = relay.state_json()["peers"]
            .as_array()
            .is_some_and(|peers| peers.iter().take(2).all(|peer| peer["state"] == "absent"));
        let brief = |end: &End| {
            let state = end.state();
            format!(
                "tick {} phase {} waiting {:?} confirmed {}",
                end.tick(),
                state["phase"],
                end.session
                    .rollback()
                    .map(|r| r.waiting_for(end.tick() + 1)),
                state["confirmed_tick"]
            )
        };
        let ticks: Vec<u64> = [Some(&a), Some(&b), late.as_ref(), fourth.as_ref()]
            .into_iter()
            .flatten()
            .map(|end| end.tick())
            .collect();
        if ticks != ticks_then {
            ticks_then = ticks;
            progressed_at = now;
        }
        assert!(
            now - progressed_at < 3000,
            "nobody stepped for 3000 loops: a [{}] b [{}] c [{}] d [{}]; relay said: {said:#?}",
            brief(&a),
            brief(&b),
            late.as_ref().map_or("-".to_owned(), brief),
            fourth.as_ref().map_or("-".to_owned(), brief)
        );
        if !originals_gone {
            a.frame(now);
            b.frame(now);
        }
        if let Some(late) = late.as_mut() {
            late.frame(now);
        }
        if let Some(fourth) = fourth.as_mut() {
            fourth.frame(now);
        }
        if started_at.is_none() && a.peer.running() {
            started_at = Some(now);
        }
        if let Some(started_at) = started_at
            && now == started_at + 60
        {
            let mut newcomer = End::connect_in(&relay, &world, 2, "cyd", 3, four, 0);
            assert!(
                welcomed(now, &mut relay_now, &mut relay, &mut newcomer, &mut said),
                "the late joiner was not welcomed: {:#?}",
                said
            );
            late = Some(newcomer);
        }
        // The originals leave once the late joiner caught up and played a while with them.
        if originals_left_at.is_none()
            && late
                .as_ref()
                .is_some_and(|late| *late.peer.phase() == Phase::Running && late.tick() >= 120)
        {
            a.peer.leave();
            b.peer.leave();
            originals_left_at = Some(now);
        }
        // A hundred ticks later a fourth comes, on the seat nobody ever had.
        if let Some(left_at) = originals_left_at
            && now == left_at + 100
        {
            let mut newcomer = End::connect_in(&relay, &world, 3, "dee", 4, four, 0);
            // Served or refused, the test says below: here it is only waited for.
            let _ = welcomed(now, &mut relay_now, &mut relay, &mut newcomer, &mut said);
            fourth = Some(newcomer);
        }
        // A fourth that was refused counts no more: the relay closed its connection.
        if fourth
            .as_ref()
            .is_some_and(|fourth| matches!(fourth.peer.phase(), Phase::Refused(_)))
        {
            break;
        }
        match (late.as_mut(), fourth.as_mut()) {
            (Some(late), Some(fourth)) if originals_gone => settle(
                now,
                &mut relay_now,
                &mut relay,
                &mut [late, fourth],
                &mut said,
            ),
            (Some(late), Some(fourth)) => settle(
                now,
                &mut relay_now,
                &mut relay,
                &mut [&mut a, &mut b, late, fourth],
                &mut said,
            ),
            (Some(late), None) if originals_gone => {
                settle(now, &mut relay_now, &mut relay, &mut [late], &mut said)
            }
            (Some(late), None) => settle(
                now,
                &mut relay_now,
                &mut relay,
                &mut [&mut a, &mut b, late],
                &mut said,
            ),
            _ => settle(
                now,
                &mut relay_now,
                &mut relay,
                &mut [&mut a, &mut b],
                &mut said,
            ),
        }
        let failed = !a.errors.is_empty() || !b.errors.is_empty();
        // The loop ends when every end it reads below is confirmed at the end tick: the
        // fourth's confirmation says the late joiner's inputs are final there, not that
        // the late joiner stepped them (it may still stand on a prediction of the fourth's
        // last record, or a tick behind: 2026-12-29).
        let fourth_done = fourth.as_ref().is_some_and(|fourth| {
            fourth.peer.running()
                && confirmed(fourth)
                && late
                    .as_ref()
                    .is_some_and(|late| late.peer.running() && confirmed(late))
        });
        if failed || fourth_done {
            break;
        }
        if fourth
            .as_ref()
            .is_some_and(|fourth| matches!(fourth.peer.phase(), Phase::Failed(_)))
        {
            break;
        }
        assert!(
            originals_left_at.is_none_or(|left| now < left + 3000),
            "the fourth was not served or refused; relay said: {said:#?}; fourth {:?}",
            fourth.as_ref().map(|fourth| fourth.peer.phase())
        );
    }
    a.refused_nothing("a");
    b.refused_nothing("b");
    let mut fourth = fourth.expect("the fourth connected");
    let phase = fourth.peer.phase();
    assert!(
        matches!(phase, Phase::Running),
        "the fourth was not served: {phase:?}; relay said: {said:#?}; fourth {:?}",
        fourth.state()
    );
    let mut late = late.expect("the late joiner connected");
    late.refused_nothing("c");
    fourth.refused_nothing("d");
    assert!(
        said.iter().any(|line| {
            line.contains("Peer 2 is asked for the records peer 3 replays")
                || line.contains("asked for the records peer 3 replays")
        }),
        "{said:#?}"
    );
    // The hashes of the last tick as each stepped it, as relay_dig reads them.
    let hash_at_end = |end: &mut End| -> String {
        let hash = end
            .session
            .rollback()
            .and_then(|rollback| rollback.hash_of_tick(end_ticks()))
            .expect("the hash of the last tick is kept");
        format!("{hash:016x}")
    };
    let hash_c = hash_at_end(&mut late);
    let hash_d = hash_at_end(&mut fourth);
    assert_eq!(
        hash_c, hash_d,
        "the fourth ended on another hash; relay said: {said:#?}"
    );
    for (who, end) in [("c", &late), ("d", &fourth)] {
        let state = end.state();
        assert_eq!(state["desync"], Value::Null, "{who}: {state}");
        assert_eq!(state["beyond_window"], Value::Null, "{who}: {state}");
        assert!(
            state["confirmed_tick"]
                .as_u64()
                .is_some_and(|tick| tick >= end_ticks()),
            "{who}: {state}"
        );
    }
    assert_eq!(relay.stats().refused, 0, "{said:#?}");
}

/// Before the start nobody is told a seat is left: the first peers of a waiting room are not
/// told `Left` for the players still on their way. The start tells the absent ones. Until
/// 2026-12-28 a newcomer was told the absent seats whatever the phase, and the first peer of a
/// waiting room heard that every other seat had left.
#[test]
fn before_the_start_nobody_is_told_a_seat_is_left_the_start_tells_the_absent_ones() {
    let world = walkers();
    let mut relay = Relay::bind("127.0.0.1:0", 3, &world).unwrap();
    relay.start_wait(u64::MAX);
    let mut a = End::connect(&relay, &world, 0, "ana", 1);
    let mut said = Vec::new();
    let mut relay_now = 0;
    let mut now = 0;
    // Until the relay's welcome is read, in wall time and with no tick spent: the card comes
    // over the socket once the relay took the connection, and on a loaded machine that takes
    // longer than a peer's 300 ticks of patience (`welcomed`).
    assert!(
        welcomed(now, &mut relay_now, &mut relay, &mut a, &mut said),
        "the first peer was not welcomed: {:#?}",
        said
    );
    assert!(
        a.events.iter().any(|event| matches!(
            event,
            PeerEvent::Welcomed {
                seat: 0,
                late: false
            }
        )),
        "{:?}",
        a.events
    );
    assert!(
        !a.events
            .iter()
            .any(|event| matches!(event, PeerEvent::Left { .. })),
        "the first peer is told nobody left before the start: {:?}",
        a.events
    );
    let mut b = End::connect(&relay, &world, 1, "ben", 2);
    assert!(
        welcomed(now, &mut relay_now, &mut relay, &mut b, &mut said),
        "the second peer was not welcomed: {:#?}",
        said
    );
    // (Who joined is told at the start too: in the waiting room a peer hears only welcomes.)
    for (who, end) in [("a", &a), ("b", &b)] {
        assert!(
            end.events
                .iter()
                .any(|event| matches!(event, PeerEvent::Welcomed { .. })),
            "{who}: {:?}",
            end.events
        );
        assert!(
            !end.events
                .iter()
                .any(|event| matches!(event, PeerEvent::Left { .. })),
            "{who} is told nobody left before the start: {:?}",
            end.events
        );
    }
    // The start is let go: the absent seat is told then, and the session starts.
    assert!(!relay.started().is_some(), "held until now");
    relay.start_wait(0);
    for _ in 0..40 {
        now += 1;
        a.frame(now);
        b.frame(now);
        settle(
            now,
            &mut relay_now,
            &mut relay,
            &mut [&mut a, &mut b],
            &mut said,
        );
    }
    assert!(relay.started().is_some(), "{said:#?}");
    for (who, end) in [("a", &a), ("b", &b)] {
        assert!(
            end.events
                .iter()
                .any(|event| matches!(event, PeerEvent::Left { seat: 2 })),
            "{who}: the start tells the absent seat: {:?}",
            end.events
        );
        assert!(
            *end.peer.phase() == Phase::Running,
            "{who}: {:?}",
            end.peer.phase()
        );
    }
    a.refused_nothing("a");
    b.refused_nothing("b");
}

/// A session at a relay, as the tests of a seat that is given again play it: the relay of
/// `seats` seats with the faults of the first test, the ends by the order they came, and
/// what the relay said. One [`Again::turn`] pumps the relay, frames every end that is there,
/// and waits by counts until what was sent arrived.
struct Again {
    relay: Relay,
    relay_now: u64,
    now: u64,
    said: Vec<String>,
    world: World,
}

/// The settings of a session of two at the relay.
fn two() -> RollbackSettings {
    RollbackSettings {
        peers: 2,
        input_delay_ticks: 2,
        ..RollbackSettings::default()
    }
}

impl Again {
    fn new(world: World, seats: u8) -> Again {
        let mut relay = Relay::bind("127.0.0.1:0", seats, &world).unwrap();
        relay.faults(Profile {
            latency_ticks: 2,
            jitter_ticks: 1,
            loss_per_mille: 50,
            duplicate_per_mille: 10,
        });
        // The session starts once every end that is there said hello.
        relay.start_wait(u64::MAX);
        Again {
            relay,
            relay_now: 0,
            now: 0,
            said: Vec::new(),
            world,
        }
    }

    fn end(&self, seat: u8, own: &str, seed: u64, settings: RollbackSettings, token: u64) -> End {
        End::connect_in(&self.relay, &self.world, seat, own, seed, settings, token)
    }

    /// [`welcomed`] for newcomers made by [`Again::end`], before any turn: a turn steps both
    /// clocks, and a newcomer's 300 ticks of patience would be spent before the relay took
    /// its connection. Gives whether each was welcomed; a refused or failed one ends its own
    /// wait at once (the caller asserts its sentence).
    fn welcome(&mut self, ends: &mut [&mut End]) -> Vec<bool> {
        let mut answers = Vec::new();
        for end in ends.iter_mut() {
            answers.push(welcomed(
                self.now,
                &mut self.relay_now,
                &mut self.relay,
                end,
                &mut self.said,
            ));
        }
        answers
    }

    /// One turn of the session over `ends`. The start is let go once every end waits for it.
    fn turn(&mut self, ends: &mut [&mut End]) {
        self.now += 1;
        self.relay_now += 1;
        for event in self.relay.pump(self.relay_now) {
            self.said
                .push(format!("now {}: {}", self.now, event.line()));
        }
        if !ends.is_empty() && ends.iter().all(|end| *end.peer.phase() == Phase::Waiting) {
            self.relay.start_wait(0);
        }
        for end in ends.iter_mut() {
            end.frame(self.now);
        }
        self.settled(ends);
    }

    /// Waits until what was sent arrived, by counts, as [`settle`] does, but says anew each
    /// round which ends count: one the relay refused, superseded or let go (its phase says
    /// so, or the relay has its seat absent) leaves the counts, since the relay forgot its
    /// link. Bounded: ten seconds without progress, sixty in all.
    fn settled(&mut self, ends: &mut [&mut End]) {
        let whole = std::time::Instant::now();
        let mut since = std::time::Instant::now();
        let mut before = String::new();
        loop {
            assert!(
                whole.elapsed() < std::time::Duration::from_secs(60),
                "the frames kept coming for 60 s: {}",
                self.relay.state_json()
            );
            self.relay_now += 1;
            for event in self.relay.pump(self.relay_now) {
                self.said
                    .push(format!("now {}: {}", self.now, event.line()));
            }
            for end in ends.iter_mut() {
                end.events
                    .extend(end.peer.before_tick(self.now, &mut end.session));
            }
            let live = |end: &End| {
                !matches!(end.peer.phase(), Phase::Refused(_))
                    && self.relay.state_json()["peers"][usize::from(end.peer.seat())]["state"]
                        != "absent"
            };
            let sent_to_relay: u64 = ends
                .iter()
                .filter(|end| live(end))
                .map(|end| end.peer.counters().packets_sent)
                .sum();
            let read_by_relay = self.relay.counters().packets_received;
            let sent_by_relay = self.relay.counters().packets_sent;
            let read_by_peers: u64 = ends
                .iter()
                .filter(|end| live(end))
                .map(|end| end.peer.counters().packets_received)
                .sum();
            if read_by_relay == sent_to_relay && read_by_peers == sent_by_relay {
                break;
            }
            let seen = format!(
                "{read_by_relay}/{sent_to_relay} {read_by_peers}/{sent_by_relay} {:?}",
                ends.iter()
                    .map(|end| (end.peer.seat(), end.peer.phase().name(), end.tick()))
                    .collect::<Vec<_>>()
            );
            if seen != before {
                before = seen;
                since = std::time::Instant::now();
            } else if since.elapsed() > std::time::Duration::from_secs(10) {
                panic!("the frames did not arrive in 10 s without progress: {seen}");
            }
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
    }

    /// Turns until `done` (the turn's number and the ends), saying who waits for whom when
    /// nobody steps for three thousand.
    fn until(&mut self, ends: &mut [&mut End], mut done: impl FnMut(u64, &[&mut End]) -> bool) {
        let mut progressed_at = 0;
        let mut ticks_then: Vec<u64> = Vec::new();
        loop {
            self.turn(ends);
            let ticks: Vec<u64> = ends.iter().map(|end| end.tick()).collect();
            if ticks != ticks_then {
                ticks_then = ticks;
                progressed_at = self.now;
            }
            assert!(
                self.now - progressed_at < 3000,
                "nobody stepped for 3000 loops: {:?}; relay said: {said:#?}",
                ends.iter()
                    .map(|end| format!(
                        "seat {} tick {} phase {:?} waiting {:?}",
                        end.peer.seat(),
                        end.tick(),
                        end.peer.phase().name(),
                        end.session
                            .rollback()
                            .map(|r| r.waiting_for(end.tick() + 1))
                    ))
                    .collect::<Vec<_>>(),
                said = self.said
            );
            if done(self.now, ends) {
                break;
            }
            assert!(
                self.now < 20_000,
                "the session did not end; relay said: {:#?}",
                self.said
            );
        }
    }

    /// The hash of the last tick as each peer stepped it (`relay_dig` reads them so).
    fn hash_at_end(end: &mut End, tick: u64) -> String {
        // Not kept: the peer stands short of the tick (held by the barrier while the others
        // ended the session), and the ticks it confirmed above its stand were predictions.
        end.session
            .rollback()
            .and_then(|rollback| rollback.hash_of_tick(tick))
            .map_or("not kept".to_string(), |hash| format!("{hash:016x}"))
    }

    /// The token is in nothing a host shows: no state of the relay or of a peer, no line the
    /// relay said, no event a peer was told, no sentence of a refusal.
    fn token_in_nothing(&self, ends: &[&mut End], token: u64) {
        let token = token.to_string();
        assert!(
            !self.relay.state_json().to_string().contains(&token),
            "the relay's state names the token: {}",
            self.relay.state_json()
        );
        assert!(
            !self.said.iter().any(|line| line.contains(&token)),
            "the relay's lines name the token: {:#?}",
            self.said
        );
        for end in ends {
            let state = end.state();
            assert!(
                !state.to_string().contains(&token),
                "a peer's state names the token: {state}"
            );
            let lines: Vec<String> = end.events.iter().map(|event| event.line()).collect();
            assert!(
                !lines.iter().any(|line| line.contains(&token)),
                "a peer's events name the token: {lines:#?}"
            );
        }
    }
}

/// The last tick the tests of a seat that is given again run to: the harness's end
/// ([`end_ticks`]), which every peer holds at; the return comes about a hundred ticks after
/// the start.
fn again_end() -> u64 {
    end_ticks()
}

/// A player comes back on the seat it left, with the token of its welcome: `b` leaves (or
/// its line is cut without a word: the end is dropped, the relay sees the connection end),
/// `a` goes on alone, and `b`'s player joins again at the same seat with the token. The relay
/// seats it as a late joiner on the seat that was used before; both end on one hash. The
fn comes_back(cut: bool) -> String {
    let world = walkers();
    let mut again = Again::new(world, 2);
    let mut a = again.end(0, "ana", 1, two(), 0);
    let mut b = again.end(1, "ben", 2, two(), 0);
    assert!(
        again.welcome(&mut [&mut a, &mut b]).iter().all(|&ok| ok),
        "{:#?}",
        again.said
    );
    again.until(&mut [&mut a, &mut b], |_, ends| {
        ends.iter()
            .all(|end| end.peer.running() && end.tick() >= 60)
    });
    let token = b.peer.token().expect("the welcome gave the seat's token");
    assert_ne!(token, 0);
    let left_at = again.now;
    if cut {
        drop(b);
    } else {
        b.peer.leave();
    }
    // The other goes on alone; the seat is the relay's to give again.
    again.until(&mut [&mut a], |now, _| now == left_at + 40);
    assert!(
        again.relay.state_json()["peers"][1]["state"] == "absent",
        "{}",
        again.relay.state_json()
    );
    assert_eq!(again.relay.state_json()["peers"][1]["held"]["takings"], 1);
    let mut b = again.end(1, "ben", 12, two(), token);
    assert!(again.welcome(&mut [&mut b])[0], "{:#?}", again.said);
    again.until(&mut [&mut a, &mut b], |_, ends| {
        ends.iter().all(|end| {
            end.peer.running()
                && end.state()["confirmed_tick"]
                    .as_u64()
                    .is_some_and(|tick| tick >= again_end())
        })
    });
    for (who, end) in [("a", &a), ("b", &b)] {
        let state = end.state();
        assert_eq!(state["phase"], "running", "{who}: {state}");
        assert_eq!(state["desync"], Value::Null, "{who}: {state}");
        assert_eq!(state["beyond_window"], Value::Null, "{who}: {state}");
        assert_eq!(end.tick(), again_end(), "{who}");
        end.refused_nothing(who);
    }
    assert_eq!(
        Again::hash_at_end(&mut a, again_end()),
        Again::hash_at_end(&mut b, again_end())
    );
    // The seat's second holder: the returning peer's packets say epoch 2, and `a` knows it.
    assert_eq!(b.state()["epoch"], 2, "{}", b.state());
    assert_eq!(a.state()["links"][1]["epoch"], 2, "{}", a.state());
    assert!(
        (90..=140).contains(&b.peer.start_tick()),
        "the returning peer replayed to {}",
        b.peer.start_tick()
    );
    assert!(
        again
            .said
            .iter()
            .any(|line| line.contains("Peer 1 joined late and stands at tick")),
        "{:#?}",
        again.said
    );
    let left = a
        .events
        .iter()
        .rposition(|event| matches!(event, PeerEvent::Left { seat: 1 }))
        .expect("a was told b left");
    let joined = a
        .events
        .iter()
        .rposition(|event| matches!(event, PeerEvent::Joined { seat: 1 }))
        .expect("a was told b joined again");
    assert!(
        left < joined,
        "told left, then joined again: {:?}",
        a.events
    );
    assert!(
        b.events.iter().any(|event| matches!(
            event,
            PeerEvent::Welcomed {
                seat: 1,
                late: true
            }
        )),
        "{:?}",
        b.events
    );
    assert_eq!(again.relay.stats().refused, 0, "{:#?}", again.said);
    assert_eq!(again.relay.stats().superseded, 0);
    assert_eq!(again.relay.state_json()["peers"][1]["held"]["takings"], 2);
    again.token_in_nothing(&[&mut a, &mut b], token);
    Again::hash_at_end(&mut a, again_end())
}

#[test]
fn a_player_who_left_comes_back_on_its_seat_with_its_token_and_all_end_on_one_hash() {
    comes_back(false);
}

#[test]
fn a_player_whose_line_was_cut_without_a_word_comes_back_on_its_seat_and_all_end_on_one_hash() {
    comes_back(true);
}

/// A holder that runs when it drops out comes back after two hundred ticks: its character
/// stands still from the tick after its last word on every peer (who drops out while running
/// no longer runs on for ever), nobody is told `beyond_window`, and all end on one hash with
/// equal logs. Until 2026-12-28 the survivors stepped the character on its last record, and
/// the one who came back said "every control let go" for the ticks it caught up in: that was
/// news, and beyond the window.
#[test]
fn a_holder_that_runs_when_it_drops_out_comes_back_after_two_hundred_ticks_and_stands_still_from_its_word()
 {
    let world = walkers();
    let mut again = Again::new(world, 2);
    let mut a = again.end(0, "ana", 1, two(), 0);
    let mut b = again.end(1, "ben", 2, two(), 0);
    assert!(
        again.welcome(&mut [&mut a, &mut b]).iter().all(|&ok| ok),
        "{:#?}",
        again.said
    );
    again.until(&mut [&mut a, &mut b], |_, ends| {
        ends.iter()
            .all(|end| end.peer.running() && end.tick() >= 100)
    });
    let ben = b.own;
    let token = b.peer.token().expect("the welcome gave the seat's token");
    b.peer.leave();
    let left_at = again.now;
    again.until(&mut [&mut a], |now, _| now == left_at + 40);
    // The released tick: the last tick `a`'s log holds a record of the character, which is
    // idle (the word ends with letting go), and after which it is never logged again. The
    // character stands still from there: where it stood at the released tick is where it
    // stands two hundred ticks on.
    let released_at = {
        let log = a.session.rollback().unwrap().log_since(0);
        let (tick, record) = log
            .iter()
            .rev()
            .find_map(|kept| {
                kept.records
                    .iter()
                    .find(|record| record.entity == ben)
                    .map(|record| (kept.tick, record.clone()))
            })
            .expect("the word is in the log");
        assert!(
            record.input.is_idle(),
            "the last word ends with letting go: {record:?}"
        );
        tick
    };
    let stood = |end: &End| {
        end.session
            .live()
            .and_then(|sim| sim.character_state(ben))
            .expect("the character is simulated")
            .position
    };
    again.until(&mut [&mut a], |now, _| now == left_at + 60);
    let still = stood(&a);
    again.until(&mut [&mut a], |now, _| now == left_at + 80);
    assert_eq!(
        stood(&a),
        still,
        "the character stands still on the survivor: {:?}",
        a.state()["desync"]
    );
    let mut b = again.end(1, "ben", 31, two(), token);
    assert!(again.welcome(&mut [&mut b])[0], "{:#?}", again.said);
    // Two hundred ticks after it dropped out it is back and plays; the end is the harness's.
    again.until(&mut [&mut a, &mut b], |_, ends| {
        ends.iter().all(|end| {
            end.peer.running() && end.tick() >= (released_at + 200).min(end_ticks() - 10)
        })
    });
    again.until(&mut [&mut a, &mut b], |_, ends| {
        ends.iter().all(|end| {
            end.state()["confirmed_tick"]
                .as_u64()
                .is_some_and(|tick| tick >= again_end())
        })
    });
    for (who, end) in [("a", &a), ("b", &b)] {
        let state = end.state();
        assert_eq!(state["desync"], Value::Null, "{who}: {state}");
        assert_eq!(state["beyond_window"], Value::Null, "{who}: {state}");
        assert_eq!(end.tick(), again_end(), "{who}");
        end.refused_nothing(who);
    }
    assert_eq!(
        stood(&a),
        stood(&b),
        "the character stands where it stood on both"
    );
    let log_a = a.session.rollback().unwrap().log_since(0);
    let log_b = b.session.rollback().unwrap().log_since(0);
    assert_eq!(log_a, log_b, "the survivors keep one log");
    assert!(
        log_a.iter().any(|kept| kept.tick == released_at),
        "the released tick is logged"
    );
    let hash = Again::hash_at_end(&mut a, again_end());
    assert_eq!(hash, Again::hash_at_end(&mut b, again_end()), "b");
}

/// Twice: the player leaves and comes back, leaves and comes back again, the seat's third
/// holder, and both end on one hash.
#[test]
fn a_player_comes_back_twice_on_its_seat_and_all_end_on_one_hash() {
    let world = walkers();
    let mut again = Again::new(world, 2);
    let mut a = again.end(0, "ana", 1, two(), 0);
    let mut b = again.end(1, "ben", 2, two(), 0);
    assert!(
        again.welcome(&mut [&mut a, &mut b]).iter().all(|&ok| ok),
        "{:#?}",
        again.said
    );
    again.until(&mut [&mut a, &mut b], |_, ends| {
        ends.iter()
            .all(|end| end.peer.running() && end.tick() >= 60)
    });
    let token = b.peer.token().expect("the welcome gave the seat's token");
    let mut epochs = Vec::new();
    for round in 0..2 {
        b.peer.leave();
        let left_at = again.now;
        again.until(&mut [&mut a], |now, _| now == left_at + 30);
        let mut back = again.end(1, "ben", 12 + round, two(), token);
        assert!(again.welcome(&mut [&mut back])[0], "{:#?}", again.said);
        again.until(&mut [&mut a, &mut back], |_, ends| {
            ends.iter()
                .all(|end| end.peer.running() && end.tick() >= 110 + 40 * round)
        });
        assert_eq!(back.state()["epoch"], json!(round + 2), "{}", back.state());
        assert_eq!(a.state()["links"][1]["epoch"], json!(round + 2));
        epochs.push(back.peer.start_tick());
        b = back;
    }
    again.until(&mut [&mut a, &mut b], |_, ends| {
        ends.iter().all(|end| {
            end.state()["confirmed_tick"]
                .as_u64()
                .is_some_and(|tick| tick >= again_end())
        })
    });
    for end in [&mut a, &mut b] {
        let state = end.state();
        assert_eq!(state["desync"], Value::Null, "{state}");
        assert_eq!(end.tick(), again_end());
        end.refused_nothing("peer");
    }
    assert_eq!(
        Again::hash_at_end(&mut a, again_end()),
        Again::hash_at_end(&mut b, again_end())
    );
    assert_eq!(again.relay.state_json()["peers"][1]["held"]["takings"], 3);
    assert_eq!(again.relay.stats().refused, 0);
    again.token_in_nothing(&[&mut a, &mut b], token);
}

/// Three peers over the lossy relay: `c` leaves at tick 100 and comes back at 140 while the
/// others roll back on late records; its last packets under way come after the seat was
/// given again and are refused. The three end on one hash.
#[test]
fn a_player_comes_back_while_the_others_roll_back_and_all_end_on_one_hash() {
    let world = walkers();
    let mut again = Again::new(world, 3);
    let mut a = again.end(0, "ana", 1, settings(), 0);
    let mut b = again.end(1, "ben", 2, settings(), 0);
    let mut c = again.end(2, "cyd", 3, settings(), 0);
    assert!(
        again
            .welcome(&mut [&mut a, &mut b, &mut c])
            .iter()
            .all(|&ok| ok),
        "{:#?}",
        again.said
    );
    again.until(&mut [&mut a, &mut b, &mut c], |_, ends| {
        ends.iter()
            .all(|end| end.peer.running() && end.tick() >= 100)
    });
    let token = c.peer.token().expect("the welcome gave the seat's token");
    c.peer.leave();
    let rollbacks = a.state()["rollbacks"].as_u64().unwrap();
    let left_at = again.now;
    again.until(&mut [&mut a, &mut b], |now, _| now == left_at + 40);
    // The survivors step the seat's last ticks on the seat's last word, the same for both:
    // one hash, one log, whoever lost a frame of the seat on the way. Compared at a tick
    // both confirmed, the lesser head: one survivor may have confirmed one or two ticks
    // more than the other, and what the other only stepped on a prediction, or did not
    // step yet, is neither final nor kept (2026-12-29).
    let head = a.state()["confirmed_tick"].as_u64().unwrap();
    let lesser = head.min(b.state()["confirmed_tick"].as_u64().unwrap());
    assert_eq!(
        Again::hash_at_end(&mut a, lesser),
        Again::hash_at_end(&mut b, lesser),
        "the survivors part at tick {lesser}, the lesser head ({head} against {}), before \
         the return",
        b.state()["confirmed_tick"]
    );
    let to = |log: Vec<TickInputs>, tick: u64| -> Vec<TickInputs> {
        log.into_iter().filter(|kept| kept.tick <= tick).collect()
    };
    assert_eq!(
        to(a.session.rollback().unwrap().log_since(0), lesser),
        to(b.session.rollback().unwrap().log_since(0), lesser),
        "the survivors keep different logs to tick {lesser}, the lesser head, before the return"
    );
    let mut c = again.end(2, "cyd", 13, settings(), token);
    assert!(again.welcome(&mut [&mut c])[0], "{:#?}", again.said);
    again.until(&mut [&mut a, &mut b, &mut c], |_, ends| {
        ends.iter().all(|end| {
            end.peer.running()
                && end.state()["confirmed_tick"]
                    .as_u64()
                    .is_some_and(|tick| tick >= again_end())
        })
    });
    for (who, end) in [("a", &a), ("b", &b), ("c", &c)] {
        let state = end.state();
        assert_eq!(state["desync"], Value::Null, "{who}: {state}");
        assert_eq!(state["beyond_window"], Value::Null, "{who}: {state}");
        assert_eq!(end.tick(), again_end(), "{who}");
        end.refused_nothing(who);
    }
    let hash = Again::hash_at_end(&mut a, again_end());
    assert_eq!(hash, Again::hash_at_end(&mut b, again_end()), "b");
    assert_eq!(hash, Again::hash_at_end(&mut c, again_end()), "c");
    assert!(
        a.state()["rollbacks"].as_u64().unwrap() > rollbacks,
        "the others rolled back after the seat was given again: {}",
        a.state()["rollbacks"]
    );
    again.token_in_nothing(&[&mut a, &mut b, &mut c], token);
}

/// A seat that was taken and is empty now is counted by a newcomer as the survivors count
/// it (`newcomer_beside_an_empty_seat`): the relay's welcome says the epoch last said of it.
#[test]
fn a_newcomer_beside_an_empty_seat_counts_the_holders_the_survivors_count() {
    newcomer_beside_an_empty_seat(false, false);
}

/// As [`a_newcomer_beside_an_empty_seat_counts_the_holders_the_survivors_count`], but a
/// joiner was seated on the empty seat and broke off before its first `Ready`: its takings
/// rose, and nobody heard of it, so its seat counts 0 on all, and the newcomer is told
/// nothing of it. Until 2026-12-29 the welcome said 1 for such a seat, the newcomer's count
/// was one too high for good, and no hash between it and a survivor was ever compared.
#[test]
fn a_seat_whose_only_taker_broke_off_before_its_ready_counts_no_holder_for_a_newcomer() {
    newcomer_beside_an_empty_seat(true, false);
}

/// As [`a_newcomer_beside_an_empty_seat_counts_the_holders_the_survivors_count`], but the
/// newcomer takes its seat right after the holder left, before the survivors confirmed a
/// tick past the seat's let-go. The log it replays ends at the confirmed head, below the
/// let-go, and the `Left` with the seat's last word was said before it came: the welcome
/// tells it the last word, and it steps the seat's last ticks on the same records as the
/// survivors, whoever lost a frame. Until 2026-12-29 it repeated the seat's last real input
/// above the head, the survivors stepped the let-go, and it was told parted at the first
/// confirmed tick above the head.
#[test]
fn a_newcomer_right_after_a_seat_left_is_told_its_last_word_and_steps_the_same_ticks() {
    newcomer_beside_an_empty_seat(false, true);
}

/// Frames `ends` (and pumps the relay) until every end confirmed `tick`; bounded by 3000
/// loops without a tick moving anywhere.
fn play_until(
    now: &mut u64,
    relay_now: &mut u64,
    relay: &mut Relay,
    ends: &mut [&mut End],
    said: &mut Vec<String>,
    tick: u64,
) {
    let mut progressed_at = 0;
    let mut ticks_then: Vec<u64> = Vec::new();
    loop {
        *now += 1;
        *relay_now += 1;
        for event in relay.pump(*relay_now) {
            said.push(format!("now {now}: {}", event.line()));
        }
        let ticks: Vec<u64> = ends.iter().map(|end| end.tick()).collect();
        if ticks != ticks_then {
            ticks_then = ticks.clone();
            progressed_at = *now;
        }
        if *now - progressed_at >= 3000 {
            let facts: Vec<Value> = ends
                .iter()
                .map(|end| {
                    let state = end.state();
                    json!({
                        "seat": end.peer.seat(),
                        "tick": end.tick(),
                        "confirmed": state["confirmed_tick"],
                        "phase": end.peer.phase().name(),
                        "waiting": end.session.rollback().map(|r| r.waiting_for(end.tick() + 1)),
                        "pacing": end.session.rollback().map(|r| r.pacing_for(end.tick() + 1)),
                        "plays": end.session.rollback().map(|r| r.plays_now()),
                        "catch_up": end.session.rollback().map(|r| r.catch_up_ticks()),
                        "bad_packets": state["bad_packets"],
                        "counted": state["counted"],
                        "errors": end.errors,
                        "events_tail": end.events.iter().rev().take(6).map(|e| e.line()).collect::<Vec<_>>(),
                        "links": state["links"],
                    })
                })
                .collect();
            let path = std::env::temp_dir().join("gamecraft-standstill.json");
            let _ = std::fs::write(
                &path,
                serde_json::to_string_pretty(&facts).unwrap_or_default(),
            );
        }
        assert!(
            *now - progressed_at < 3000,
            "nobody stepped for 3000 loops: {:?}; relay said: {said:#?}",
            ends.iter()
                .map(|end| {
                    let state = end.state();
                    format!(
                        "seat {} tick {} confirmed {:?} phase {:?} waiting {:?} pacing {:?} links {:?}",
                        end.peer.seat(),
                        end.tick(),
                        state["confirmed_tick"],
                        end.peer.phase().name(),
                        end.session.rollback().map(|r| r.waiting_for(end.tick() + 1)),
                        end.session.rollback().map(|r| r.pacing_for(end.tick() + 1)),
                        state["links"].as_array().map(|links| {
                            links
                                .iter()
                                .map(|l| {
                                    json!({
                                        "seat": l["seat"],
                                        "stood": l["stood"],
                                        "known": l["known_tick"],
                                        "heard": l["heard"],
                                        "left": l["left"],
                                        "behind": l["behind"],
                                    })
                                })
                                .collect::<Vec<_>>()
                        }),
                    )
                })
                .collect::<Vec<_>>(),
        );
        for end in ends.iter_mut() {
            end.frame(*now);
        }
        if ends.iter().all(|end| {
            end.state()["confirmed_tick"]
                .as_u64()
                .is_some_and(|kept| kept >= tick)
        }) {
            break;
        }
    }
    settle(*now, relay_now, relay, ends, said);
}

/// A late join within the first ticks beside an empty seat. Four seats: `a` and `b` start,
/// seat 2 is left at the start and seat 3 never taken; a newcomer takes seat 3 right after
/// the start, on a head at or near tick 0. Until 2026-12-29 a peer was told parted at tick 3
/// now and then under load (24 of 40 runs on a loaded build server): the welcome named
/// seat 2 in neither of its lists (never taken, or its only taker broke off before `Ready`),
/// so the newcomer waited for the packet of a seat nobody was coming on, stepped its first
/// ticks late, and held another hash of tick 3 than the survivors. Such a seat is left for
/// the newcomer as the survivors were told it left at the start.
#[test]
fn a_newcomer_right_after_the_start_beside_an_empty_seat_ends_on_one_hash() {
    let world = walkers_four();
    let four = RollbackSettings {
        peers: 4,
        input_delay_ticks: 2,
        ..RollbackSettings::default()
    };
    let mut relay = Relay::bind("127.0.0.1:0", 4, &world).unwrap();
    relay.start_wait(u64::MAX);
    let mut a = End::connect_in(&relay, &world, 0, "ana", 1, four, 0);
    let mut b = End::connect_in(&relay, &world, 1, "ben", 2, four, 0);
    let mut said = Vec::new();
    let mut relay_now = 0;
    let mut now = 0;
    for end in [&mut a, &mut b] {
        assert!(
            welcomed(now, &mut relay_now, &mut relay, end, &mut said),
            "a first peer was not welcomed: {:#?}",
            said
        );
    }
    relay.start_wait(0);
    settle(
        now,
        &mut relay_now,
        &mut relay,
        &mut [&mut a, &mut b],
        &mut said,
    );
    let mut d = End::connect_in(&relay, &world, 3, "dee", 4, four, 0);
    assert!(
        welcomed(now, &mut relay_now, &mut relay, &mut d, &mut said),
        "the newcomer was not welcomed: ended {:?}, its events {:?}; relay: {:#?}",
        d.peer.ended(),
        d.events
            .iter()
            .map(|event| event.line())
            .collect::<Vec<_>>(),
        said
    );
    play_until(
        &mut now,
        &mut relay_now,
        &mut relay,
        &mut [&mut a, &mut b, &mut d],
        &mut said,
        60,
    );
    let hashes = |end: &End| {
        (1..=6_u64)
            .map(|tick| {
                end.session
                    .rollback()
                    .and_then(|r| r.hash_of_tick(tick))
                    .map_or("-".to_owned(), |hash| format!("{hash:016x}"))
            })
            .collect::<Vec<_>>()
    };
    let logs = |end: &End| {
        end.session
            .rollback()
            .map(|r| r.log_since(1))
            .unwrap_or_default()
            .into_iter()
            .take_while(|kept| kept.tick <= 6)
            .map(|kept| {
                (
                    kept.tick,
                    kept.records
                        .iter()
                        .map(|record| {
                            (
                                record.entity,
                                record.input.forward,
                                record.input.right,
                                record.input.yaw_deg,
                            )
                        })
                        .collect::<Vec<_>>(),
                )
            })
            .collect::<Vec<_>>()
    };
    for (who, end, other, other_end) in [("a", &a, "b", &b), ("b", &b, "a", &a), ("d", &d, "a", &a)]
    {
        let state = end.state();
        assert_eq!(
            state["desync"],
            Value::Null,
            "{who}: {}; hashes 1..6 {who} {:?} {other} {:?}; {who} log 1..6 {:?} {other} log \
             1..6 {:?}; {who} links 2 {:?} 3 {:?}; {other} links 2 {:?} 3 {:?}; relay said \
             {said:#?}",
            state,
            hashes(end),
            hashes(other_end),
            logs(end),
            logs(other_end),
            state["links"][2],
            state["links"][3],
            other_end.state()["links"][2],
            other_end.state()["links"][3],
        );
    }
}

/// A newcomer beside a seat whose holder held one input for `still_for` ticks and left, with
/// the relay's clock starting at `relay_from`: the let-go's tick steps on one hash on all
/// three. The word carries the newest record of the seat's character; the relay keeps it for
/// good, and its records from the seats' final ticks, never from its own clock.
fn newcomer_beside_a_seat_that_held_its_key(
    holds: bool,
    still_for: u64,
    relay_from: u64,
    stays: bool,
) {
    let world = walkers_four();
    let four = RollbackSettings {
        peers: 4,
        input_delay_ticks: 2,
        ..RollbackSettings::default()
    };
    let mut relay = Relay::bind("127.0.0.1:0", 4, &world).unwrap();
    relay.start_wait(u64::MAX);
    let mut a = End::connect_in(&relay, &world, 0, "ana", 1, four, 0);
    let mut b = End::connect_in(&relay, &world, 1, "ben", 2, four, 0);
    let mut said = Vec::new();
    let mut relay_now = relay_from;
    let mut now = relay_from;
    for end in [&mut a, &mut b] {
        assert!(
            welcomed(now, &mut relay_now, &mut relay, end, &mut said),
            "a first peer was not welcomed: {:#?}",
            said
        );
    }
    relay.start_wait(0);
    settle(
        now,
        &mut relay_now,
        &mut relay,
        &mut [&mut a, &mut b],
        &mut said,
    );
    play_until(
        &mut now,
        &mut relay_now,
        &mut relay,
        &mut [&mut a, &mut b],
        &mut said,
        20,
    );
    let mut c = End::connect_in(&relay, &world, 2, "cyd", 3, four, 0);
    assert!(
        welcomed(now, &mut relay_now, &mut relay, &mut c, &mut said),
        "the late joiner was not welcomed: {:#?}",
        said
    );
    play_until(
        &mut now,
        &mut relay_now,
        &mut relay,
        &mut [&mut a, &mut b, &mut c],
        &mut said,
        60,
    );
    // `c` holds its record still (`holds`), so everything it said is acknowledged; or keeps
    // changing it every tick (the harness's walk), as a player who plays does.
    c.still = holds;
    let still_to = c.tick() + still_for;
    play_until(
        &mut now,
        &mut relay_now,
        &mut relay,
        &mut [&mut a, &mut b, &mut c],
        &mut said,
        still_to,
    );
    if !stays {
        c.peer.leave();
        settle(
            now,
            &mut relay_now,
            &mut relay,
            &mut [&mut a, &mut b],
            &mut said,
        );
        // The word carries the seat's newest record of its character, for as long as the
        // seat was held: a newcomer lets the character go on it, as a survivor does on what
        // its simulation stored. (Until 2026-12-29 a record held longer than the relay's
        // window was dropped from the word, and the character walked on where the survivors
        // let it go.)
        assert!(
            relay.state_json()["peers"][2]["held"]["last_records"]
                .as_u64()
                .is_some_and(|records| records >= 1),
            "{}",
            relay.state_json()
        );
    }
    let mut d = End::connect_in(&relay, &world, 3, "dee", 4, four, 0);
    assert!(
        welcomed(now, &mut relay_now, &mut relay, &mut d, &mut said),
        "the newcomer was not welcomed: ended {:?}, its events {:?}; relay: {:#?}",
        d.peer.ended(),
        d.events
            .iter()
            .map(|event| event.line())
            .collect::<Vec<_>>(),
        said
    );
    // The seat's characters are the hello's: the newcomer knows cyd was the seat's.
    assert_eq!(
        d.state()["links"][2]["entities"],
        json!([entity(&world, "cyd")]),
        "{}",
        d.state()
    );
    // Played on tick by tick, comparing the hash of every tick both confirmed, as it is
    // confirmed: the first tick they differ on is the parting, and the stored input of the
    // seat's character on both is written with it.
    // Twenty ticks past the newcomer's head: it lands on the head of now (it moves on while
    // the log is served), and can confirm above it only once the survivors heard of its
    // joining and sent to it, so the wait is for a tick well above its head, not a number
    // of ticks past the leaving. (Until 2026-12-29 twenty ticks past the leaving were
    // played, and the newcomer landed twenty behind: with the head that moves on it lands
    // on the present.)
    // The newcomer's head is known once its replay ended (`start_tick`): the serving takes
    // as many frames as the log has chunks, so the wait is for the replay, bounded in frames
    // from here.
    let wait_began = now;
    while d.peer.start_tick() == 0 {
        now += 1;
        relay_now += 1;
        std::thread::sleep(std::time::Duration::from_millis(1));
        for event in relay.pump(relay_now) {
            said.push(format!("now {now}: {}", event.line()));
        }
        a.frame(now);
        b.frame(now);
        if stays {
            c.frame(now);
        }
        d.frame(now);
        assert!(
            now < wait_began + 4000,
            "the newcomer's replay did not end: d {:?}; relay said: {said:#?}",
            d.state()
        );
    }
    let played_to = (d.peer.start_tick() + 20).min(end_ticks());
    if stays {
        play_until(
            &mut now,
            &mut relay_now,
            &mut relay,
            &mut [&mut a, &mut b, &mut c, &mut d],
            &mut said,
            played_to,
        );
    } else {
        play_until(
            &mut now,
            &mut relay_now,
            &mut relay,
            &mut [&mut a, &mut b, &mut d],
            &mut said,
            played_to,
        );
    }
    // The let-go's tick and the ticks after it step on one hash on all three: no parting,
    // and the ticks both still hold agree (the lesser of their confirmed heads, back to
    // the window).
    for (who, end) in [("a", &a), ("b", &b), ("d", &d)] {
        let state = end.state();
        assert_eq!(state["desync"], Value::Null, "{who}: {state}");
    }
    let lesser = a.state()["confirmed_tick"]
        .as_u64()
        .unwrap()
        .min(d.state()["confirmed_tick"].as_u64().unwrap());
    let hash = |end: &End, tick: u64| end.session.rollback().and_then(|r| r.hash_of_tick(tick));
    // Every tick from the newcomer's head to the lesser confirmed head that both hold a hash
    // of: the first one they differ on is the parting.
    let mut differing = Vec::new();
    for tick in (lesser.saturating_sub(40))..=lesser {
        let (ha, hd) = (hash(&a, tick), hash(&d, tick));
        if ha.is_some() && hd.is_some() && ha != hd {
            differing.push(tick);
        }
    }
    let first = differing.first().copied().unwrap_or(lesser);
    let around = |end: &End| {
        end.session
            .rollback()
            .map(|r| r.log_since(first.saturating_sub(3)))
            .map(|log| {
                log.into_iter()
                    .take_while(|kept| kept.tick <= first)
                    .map(|kept| json!({"tick": kept.tick, "records": kept.records}))
                    .collect::<Vec<_>>()
            })
    };
    assert!(
        differing.is_empty(),
        "a and d differ at {differing:?} (the lesser head {lesser}): a stands {} d {}; around {first}: \
         a {:#?} d {:#?}; a's link of 2 {:?} d's {:?}; the word {:?}",
        a.tick(),
        d.tick(),
        around(&a),
        around(&d),
        a.state()["links"][2],
        d.state()["links"][2],
        relay.state_json()["peers"][2]["held"],
    );
}

/// The characters an empty seat played are the hello's, not the last word's records. `c`
/// holds one input until everything of it is acknowledged (a second of the same record), so
/// its last word carries no record the packets under way do not; it leaves, and a newcomer
/// comes at once. The let-go's tick steps on one hash on all three: until 2026-12-29 the
/// newcomer joined the seat with the characters the word's records named (none), and let the
/// seat's character walk on where the survivors released it.
#[test]
fn a_newcomer_is_told_the_characters_an_empty_seat_played_though_its_last_word_names_none() {
    newcomer_beside_a_seat_that_held_its_key(true, 60, 0, false);
}

/// The same with the key held for two hundred ticks, so the newcomer arrives on a head about
/// forty ticks below the survivors (the log of 260 ticks takes 44 frames to serve, and the
/// survivors play on meanwhile). Until 2026-12-29 the test compared the hash of ticks the
/// newcomer's ring did not hold yet against the survivor's, read `Some` against `None` as a
/// parting at 261, and the held key was thought the cause: the changing player "failed" at
/// that head too. Compared only where both hold a hash, all is one.
#[test]
fn a_newcomer_is_told_the_characters_an_empty_seat_played_though_it_held_its_key_longer_than_the_window()
 {
    newcomer_beside_a_seat_that_held_its_key(true, 200, 0, false);
}

/// A player that holds one key for two hundred ticks and **stays**, and a newcomer that joins
/// while the key is held: the seat is not left, there is no word, and the newcomer replays the
/// served log. The held key is no matter of leaving.
#[test]
fn a_newcomer_beside_a_seat_that_holds_its_key_for_two_hundred_ticks_and_stays_ends_on_one_hash() {
    newcomer_beside_a_seat_that_held_its_key(true, 200, 0, true);
}

/// Four cases of a newcomer beside a seat, to tell the held key from the late head (review 13):
/// `c` changes its input every tick or holds one key, and `d` joins at a head of about 120 or
/// about 260.
#[test]
fn a_newcomer_beside_a_seat_that_changes_its_input_ends_on_one_hash_at_a_head_of_120() {
    newcomer_beside_a_seat_that_held_its_key(false, 60, 0, false);
}

#[test]
fn a_newcomer_beside_a_seat_that_changes_its_input_ends_on_one_hash_at_a_head_of_260() {
    newcomer_beside_a_seat_that_held_its_key(false, 200, 0, false);
}

/// The same with the relay's clock far on: the relay counts its pumps from when it began, and
/// a session that waited in the lobby starts at a tick far below that. The word's records are
/// kept from the ticks the seats said, never from the relay's clock.
#[test]
fn a_newcomer_beside_an_empty_seat_is_told_the_word_after_the_relay_waited_long_in_the_lobby() {
    newcomer_beside_a_seat_that_held_its_key(true, 60, 100_000, false);
}

/// What a peer stepped around `tick`, for a parting's report: the records of every tick from
/// three before to three after it (from the log while it keeps them), its links of the seats
/// that left, and the tick each left seat's let-go fell on (the last `final_tick` it heard of
/// the seat, plus one).
fn parting_facts(end: &End, tick: u64) -> Value {
    let state = end.state();
    let stepped = end
        .session
        .rollback()
        .map(|rollback| {
            rollback
                .log_since(tick.saturating_sub(3))
                .into_iter()
                .take_while(|kept| kept.tick <= tick + 3)
                .map(|kept| {
                    (
                        kept.tick,
                        kept.records
                            .iter()
                            .map(|record| {
                                (
                                    record.entity,
                                    record.input.forward,
                                    record.input.right,
                                    record.input.yaw_deg,
                                )
                            })
                            .collect::<Vec<_>>(),
                    )
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let left: Vec<Value> = state["links"]
        .as_array()
        .map(|links| {
            links
                .iter()
                .filter(|link| link["left"] == Value::Bool(true))
                .map(|link| {
                    json!({
                        "seat": link["seat"],
                        "known_tick": link["known_tick"],
                        "confirmed_tick": link["confirmed_tick"],
                        "let_go_at": link["known_tick"].as_u64().map(|known| known + 1),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    json!({
        "tick": end.tick(),
        "confirmed": state["confirmed_tick"],
        "stepped": stepped,
        "left_seats": left,
        "rollbacks": state["rollbacks"],
        "late_inputs": state["late_inputs"],
        "stale_told": state["stale_told"],
        "refused_words": state["refused_words"],
    })
}

/// Four seats: `a` and `b` start, with seats 2 and 3 open. A newcomer takes seat 3 late, on
/// `a`'s log, beside a seat that was taken and is empty now: seat 2, whose holder left for
/// good (`broke_off` false: its epoch was said in a `Joined`), or whose only taker broke off
/// before its first `Ready` (`broke_off` true: nobody ever heard of it). The relay's welcome
/// tells the newcomer what the survivors count of seat 2, so the holders of the seats it
/// counts equal the survivors': a hash it is told is compared, and the hash checks between it
/// and each survivor grow. Until 2026-12-29 the newcomer counted 0 for seat 2 when a holder
/// had left (no word between it and a survivor was ever compared), and 1 when a taker broke
/// off (its count was one too high for good).
fn newcomer_beside_an_empty_seat(broke_off: bool, right_after: bool) {
    let world = walkers_four();
    let four = RollbackSettings {
        peers: 4,
        input_delay_ticks: 2,
        ..RollbackSettings::default()
    };
    let mut relay = Relay::bind("127.0.0.1:0", 4, &world).unwrap();
    // The session starts once the two said hello, with its two other seats open.
    relay.start_wait(u64::MAX);
    let mut a = End::connect_in(&relay, &world, 0, "ana", 1, four, 0);
    let mut b = End::connect_in(&relay, &world, 1, "ben", 2, four, 0);
    let mut said = Vec::new();
    let mut relay_now = 0;
    let mut now = 0;
    for end in [&mut a, &mut b] {
        assert!(
            welcomed(now, &mut relay_now, &mut relay, end, &mut said),
            "a first peer was not welcomed: {:#?}",
            said
        );
    }
    relay.start_wait(0);
    settle(
        now,
        &mut relay_now,
        &mut relay,
        &mut [&mut a, &mut b],
        &mut said,
    );
    let holders = |end: &End| end.state()["holders"].as_u64().unwrap_or(0);
    // Two seats taken once: `a` and `b` each count 2.
    assert_eq!(holders(&a), 2, "{}", a.state());
    assert_eq!(holders(&b), 2, "{}", b.state());
    // The survivors play to a confirmed tick 20 before anybody joins: a late join within
    // the first ticks is a fault of its own (a newcomer at tick 3 on a head near the start
    // is told parted), mended apart from the holders rule.
    play_until(
        &mut now,
        &mut relay_now,
        &mut relay,
        &mut [&mut a, &mut b],
        &mut said,
        20,
    );
    if broke_off {
        // A joiner is seated on seat 2 and breaks off before its `Ready`: its connection is
        // dropped with the welcome read and no frame replayed. Nobody heard of it.
        let mut quitter = End::connect_in(&relay, &world, 2, "cyd", 3, four, 0);
        assert!(
            welcomed(now, &mut relay_now, &mut relay, &mut quitter, &mut said),
            "the joiner that breaks off was not welcomed: {:#?}",
            said
        );
        drop(quitter);
        settle(
            now,
            &mut relay_now,
            &mut relay,
            &mut [&mut a, &mut b],
            &mut said,
        );
        assert_eq!(
            relay.state_json()["peers"][2]["state"],
            "absent",
            "{}",
            relay.state_json()
        );
        assert_eq!(
            relay.state_json()["peers"][2]["held"]["takings"],
            1,
            "{}",
            relay.state_json()
        );
    } else {
        // `c` joins late, plays, and leaves for good: its seat is the relay's to give, and
        // nobody comes back on it.
        let mut c = End::connect_in(&relay, &world, 2, "cyd", 3, four, 0);
        assert!(
            welcomed(now, &mut relay_now, &mut relay, &mut c, &mut said),
            "the late joiner was not welcomed: {:#?}",
            said
        );
        let mut progressed_at = 0;
        let mut ticks_then: Vec<u64> = Vec::new();
        loop {
            now += 1;
            relay_now += 1;
            for event in relay.pump(relay_now) {
                said.push(format!("now {now}: {}", event.line()));
            }
            let ticks: Vec<u64> = [&a, &b, &c].iter().map(|end| end.tick()).collect();
            if ticks != ticks_then {
                ticks_then = ticks.clone();
                progressed_at = now;
            }
            assert!(
                now - progressed_at < 3000,
                "nobody stepped for 3000 loops: a [{}] b [{}] c [{}]; relay said: {said:#?}",
                a.state()["phase"],
                b.state()["phase"],
                c.state()["phase"]
            );
            for end in [&mut a, &mut b, &mut c] {
                end.frame(now);
            }
            if c.peer.running() && ticks.iter().all(|tick| *tick >= 60) {
                break;
            }
        }
        // Three seats taken once: all count 3.
        assert_eq!(holders(&a), 3, "{}", a.state());
        assert_eq!(holders(&b), 3, "{}", b.state());
        assert_eq!(holders(&c), 3, "{}", c.state());
        let confirmed_then = a.state()["confirmed_tick"].as_u64().unwrap_or(0);
        c.peer.leave();
        // The survivors go on past the seat's let-go and confirm there, so the log a late
        // joiner replays carries the last word; unless the newcomer comes at once.
        let mut progressed_at = 0;
        let mut ticks_then: Vec<u64> = Vec::new();
        loop {
            now += 1;
            relay_now += 1;
            for event in relay.pump(relay_now) {
                said.push(format!("now {now}: {}", event.line()));
            }
            let ticks: Vec<u64> = [&a, &b].iter().map(|end| end.tick()).collect();
            if ticks != ticks_then {
                ticks_then = ticks.clone();
                progressed_at = now;
            }
            assert!(
                now - progressed_at < 3000,
                "nobody stepped for 3000 loops: a [{}] b [{}]; relay said: {said:#?}",
                a.state()["phase"],
                b.state()["phase"]
            );
            for end in [&mut a, &mut b] {
                end.frame(now);
            }
            if right_after
                || (a.state()["confirmed_tick"]
                    .as_u64()
                    .is_some_and(|tick| tick >= confirmed_then + 12)
                    && b.state()["confirmed_tick"]
                        .as_u64()
                        .is_some_and(|tick| tick >= confirmed_then + 12))
            {
                break;
            }
        }
        settle(
            now,
            &mut relay_now,
            &mut relay,
            &mut [&mut a, &mut b],
            &mut said,
        );
        assert_eq!(
            relay.state_json()["peers"][2]["state"],
            "absent",
            "{}",
            relay.state_json()
        );
        assert_eq!(relay.state_json()["peers"][2]["held"]["takings"], 1);
    }
    // A newcomer takes the seat that was never taken, late, on `a`'s log.
    let mut d = End::connect_in(&relay, &world, 3, "dee", 4, four, 0);
    assert!(
        welcomed(now, &mut relay_now, &mut relay, &mut d, &mut said),
        "the newcomer was not welcomed: ended {:?}, its events {:?}; relay: {:#?}",
        d.peer.ended(),
        d.events
            .iter()
            .map(|event| event.line())
            .collect::<Vec<_>>(),
        said
    );
    // Right after its welcome the newcomer counts the empty seat as the survivors do: 4
    // (itself, a, b, and seat 2's holder said once) or 3 (a taker broke off before its
    // `Ready`: nobody heard, and the seat counts nothing).
    let counted = if broke_off { 3 } else { 4 };
    assert_eq!(holders(&d), counted, "{}", d.state());
    // The empty seat is joined for its last word only: nothing waits for it (it is left),
    // and it counts the one holder it had, not one more.
    assert!(
        d.session
            .rollback()
            .is_some_and(|rollback| rollback.waiting_for(d.tick() + 1).is_empty()),
        "the newcomer waits for the empty seat's packets: {}",
        d.state()
    );
    if !broke_off {
        assert_eq!(d.state()["links"][2]["left"], true, "{}", d.state());
    }
    let checks = |end: &End| end.state()["hash_checks"].as_u64().unwrap_or(0);
    let before: [u64; 3] = [checks(&a), checks(&b), checks(&d)];
    // The newcomer replays to its head, says `Ready`, is told joined, and plays on with the
    // survivors: bounded by 3000 loops without a tick moving anywhere.
    let mut progressed_at = 0;
    let mut ticks_then: Vec<u64> = Vec::new();
    loop {
        now += 1;
        relay_now += 1;
        for event in relay.pump(relay_now) {
            said.push(format!("now {now}: {}", event.line()));
        }
        let ticks: Vec<u64> = [&a, &b, &d].iter().map(|end| end.tick()).collect();
        if ticks != ticks_then {
            ticks_then = ticks.clone();
            progressed_at = now;
        }
        assert!(
            now - progressed_at < 3000,
            "nobody stepped for 3000 loops: a [{}] b [{}] d [{}]; relay said: {said:#?}",
            a.state()["phase"],
            b.state()["phase"],
            d.state()["phase"]
        );
        for end in [&mut a, &mut b, &mut d] {
            end.frame(now);
        }
        if d.peer.running()
            && ticks.iter().all(|tick| *tick >= end_ticks())
            && checks(&d) > before[2] + 20
        {
            break;
        }
    }
    settle(
        now,
        &mut relay_now,
        &mut relay,
        &mut [&mut a, &mut b, &mut d],
        &mut said,
    );
    // All three count the same holders. Until 2026-12-29 the newcomer's count was another,
    // and no word between it and a survivor was ever compared.
    for (who, end) in [("a", &a), ("b", &b), ("d", &d)] {
        assert_eq!(holders(end), counted, "{who}: {}", end.state());
    }
    let after: [u64; 3] = [checks(&a), checks(&b), checks(&d)];
    for (who, (was, is)) in [
        ("a", (before[0], after[0])),
        ("b", (before[1], after[1])),
        ("d", (before[2], after[2])),
    ] {
        assert!(
            is > was,
            "{who}'s hash checks did not grow after the newcomer came: {was} then {is}"
        );
    }
    for (who, end) in [("a", &a), ("b", &b), ("d", &d)] {
        let state = end.state();
        let at = state["desync"]["tick"].as_u64().unwrap_or(end.tick());
        assert!(
            state["desync"] == Value::Null,
            "{who} parted at {at}: {} -- facts a {:#?} b {:#?} d {:#?}; relay's held {:#?}",
            state["desync"],
            parting_facts(&a, at),
            parting_facts(&b, at),
            parting_facts(&d, at),
            relay.state_json()["peers"][2]["held"],
        );
        assert_eq!(state["holders"], counted, "{who}: {state}");
    }
}

/// A seat that leaves **during** a join, after the log was served and before the joiner ever
/// read a packet of it. The served log ended at the head with the seat still there, and a
/// word used to carry only what no survivor acknowledged: the records above the head that
/// every survivor did acknowledge were in neither, and the joiner stepped them without. The
/// relay keeps each seat's records from the lowest head a joiner still needs on, as the
/// packets pass, and the word carries them (the engine test of the word shows the gap red;
/// here the whole path runs over sockets).
#[test]
fn a_seat_that_leaves_during_a_join_gives_the_joiner_its_records_above_the_head_by_its_word() {
    let world = walkers_four();
    let four = RollbackSettings {
        peers: 4,
        input_delay_ticks: 2,
        ..RollbackSettings::default()
    };
    let mut relay = Relay::bind("127.0.0.1:0", 4, &world).unwrap();
    relay.start_wait(u64::MAX);
    let mut a = End::connect_in(&relay, &world, 0, "ana", 1, four, 0);
    let mut b = End::connect_in(&relay, &world, 1, "ben", 2, four, 0);
    let mut said = Vec::new();
    let mut relay_now = 0;
    let mut now = 0;
    for end in [&mut a, &mut b] {
        assert!(
            welcomed(now, &mut relay_now, &mut relay, end, &mut said),
            "a first peer was not welcomed: {:#?}",
            said
        );
    }
    relay.start_wait(0);
    settle(
        now,
        &mut relay_now,
        &mut relay,
        &mut [&mut a, &mut b],
        &mut said,
    );
    play_until(
        &mut now,
        &mut relay_now,
        &mut relay,
        &mut [&mut a, &mut b],
        &mut said,
        20,
    );
    let mut c = End::connect_in(&relay, &world, 2, "cyd", 3, four, 0);
    assert!(
        welcomed(now, &mut relay_now, &mut relay, &mut c, &mut said),
        "the late joiner was not welcomed: {:#?}",
        said
    );
    play_until(
        &mut now,
        &mut relay_now,
        &mut relay,
        &mut [&mut a, &mut b, &mut c],
        &mut said,
        80,
    );
    // The newcomer is welcomed, the log is asked for and served, and only then `c` leaves:
    // before any frame of the newcomer ran, so it read no packet of `c`.
    let mut d = End::connect_in(&relay, &world, 3, "dee", 4, four, 0);
    assert!(
        welcomed(now, &mut relay_now, &mut relay, &mut d, &mut said),
        "the newcomer was not welcomed: ended {:?}, its events {:?}; relay: {:#?}",
        d.peer.ended(),
        d.events
            .iter()
            .map(|event| event.line())
            .collect::<Vec<_>>(),
        said
    );
    // The log is served in the frames of `a`: frame the three until the relay says the
    // newcomer stands at its head (bounded by 3000 loops without a tick moving).
    let mut progressed_at = 0;
    let mut ticks_then: Vec<u64> = Vec::new();
    while !said.iter().any(|line| line.contains("stands at tick")) {
        now += 1;
        relay_now += 1;
        for event in relay.pump(relay_now) {
            said.push(format!("now {now}: {}", event.line()));
        }
        let ticks: Vec<u64> = [&a, &b, &d].iter().map(|end| end.tick()).collect();
        if ticks != ticks_then {
            ticks_then = ticks.clone();
            progressed_at = now;
        }
        assert!(
            now - progressed_at < 3000,
            "the log was not served: a {:?} b {:?} d {:?}; relay said {said:#?}",
            a.state()["phase"],
            b.state()["phase"],
            d.state()["phase"]
        );
        for end in [&mut a, &mut b, &mut d] {
            end.frame(now);
        }
    }
    let left_at = c.tick();
    c.peer.leave();
    settle(
        now,
        &mut relay_now,
        &mut relay,
        &mut [&mut a, &mut b, &mut d],
        &mut said,
    );
    let held = relay.state_json()["peers"][2]["held"]["last_ticks"].clone();
    assert!(
        held.as_array().is_some_and(|ticks| ticks
            .iter()
            .any(|tick| tick.as_u64().is_some_and(|tick| tick > 80))),
        "the seat's last word carries its records above the head: {held}"
    );
    play_until(
        &mut now,
        &mut relay_now,
        &mut relay,
        &mut [&mut a, &mut b, &mut d],
        &mut said,
        left_at + 30,
    );
    for (who, end) in [("a", &a), ("b", &b), ("d", &d)] {
        let state = end.state();
        let at = state["desync"]["tick"].as_u64().unwrap_or(end.tick());
        assert!(
            state["desync"] == Value::Null,
            "{who} parted at {at}: {} -- facts a {:#?} b {:#?} d {:#?}; relay's held {:#?}",
            state["desync"],
            parting_facts(&a, at),
            parting_facts(&b, at),
            parting_facts(&d, at),
            relay.state_json()["peers"][2]["held"],
        );
    }
}

/// A seat that was taken before is its holder's: a hello without the token, or with another,
/// is refused with a sentence that says so; with the token the holder is seated. While the
/// seat is held, another is refused as for a taken seat.
#[test]
fn a_hello_without_the_token_or_with_another_is_refused_the_seat_is_another_players() {
    let world = walkers();
    let mut again = Again::new(world, 2);
    let mut a = again.end(0, "ana", 1, two(), 0);
    let mut b = again.end(1, "ben", 2, two(), 0);
    assert!(
        again.welcome(&mut [&mut a, &mut b]).iter().all(|&ok| ok),
        "{:#?}",
        again.said
    );
    again.until(&mut [&mut a, &mut b], |_, ends| {
        ends.iter()
            .all(|end| end.peer.running() && end.tick() >= 60)
    });
    let token = b.peer.token().expect("the welcome gave the seat's token");
    // While the seat is held, a hello with another token is refused as for a taken seat.
    let mut stranger = again.end(1, "ben", 21, two(), token.wrapping_add(2));
    let _ = again.welcome(&mut [&mut stranger]);
    again.until(&mut [&mut a, &mut b, &mut stranger], |_, ends| {
        matches!(ends[2].peer.phase(), Phase::Refused(_))
    });
    let why = stranger.peer.ended().unwrap().to_string();
    assert!(why.contains("seat 1 is taken, by `peer1`"), "{why}");
    assert!(!why.contains(&token.to_string()));
    b.peer.leave();
    let left_at = again.now;
    again.until(&mut [&mut a], |now, _| now == left_at + 20);
    // Without the token, and with another: the seat is another player's.
    for (who, wrong) in [("none", 0), ("another", token.wrapping_add(2))] {
        let mut stranger = again.end(1, "ben", 22, two(), wrong);
        let _ = again.welcome(&mut [&mut stranger]);
        again.until(&mut [&mut a, &mut stranger], |_, ends| {
            matches!(ends[1].peer.phase(), Phase::Refused(_))
        });
        let why = stranger.peer.ended().unwrap().to_string();
        assert!(
            why.contains("seat 1 is another player's") && why.contains("token"),
            "{who}: {why}"
        );
        assert!(
            !why.contains(&token.to_string()),
            "the sentence names no token: {why}"
        );
    }
    assert_eq!(again.relay.stats().refused, 3, "{:#?}", again.said);
    assert!(
        again
            .said
            .iter()
            .any(|line| line.contains("was refused: seat 1 is another player's")),
        "{:#?}",
        again.said
    );
    assert!(
        !again
            .said
            .iter()
            .any(|line| line.contains(&token.to_string()))
    );
    // With the token, the holder is seated and served.
    let mut back = again.end(1, "ben", 23, two(), token);
    again.until(&mut [&mut a, &mut back], |_, ends| {
        ends.iter().all(|end| {
            end.peer.running()
                && end.state()["confirmed_tick"]
                    .as_u64()
                    .is_some_and(|tick| tick >= again_end())
        })
    });
    assert_eq!(
        Again::hash_at_end(&mut a, again_end()),
        Again::hash_at_end(&mut back, again_end())
    );
    assert_eq!(back.state()["epoch"], 2);
    assert_eq!(again.relay.stats().refused, 3);
    again.token_in_nothing(&[&mut a, &mut back], token);
}

/// A seat the relay still holds (the old connection is not known dead) is taken again by its
/// holder: the old connection is ended with a sentence, the others are told it left, and the
/// frames on their way to the seat reach the new holder no more. The former holder's frames
/// under way to the others count as a left peer's last ones do, and the new holder's packets
/// are told from them by the epoch. Both end on one hash.
#[test]
fn a_seat_the_relay_still_holds_is_taken_again_by_its_holder() {
    let world = walkers();
    let mut again = Again::new(world, 2);
    let mut a = again.end(0, "ana", 1, two(), 0);
    let mut b = again.end(1, "ben", 2, two(), 0);
    assert!(
        again.welcome(&mut [&mut a, &mut b]).iter().all(|&ok| ok),
        "{:#?}",
        again.said
    );
    again.until(&mut [&mut a, &mut b], |_, ends| {
        ends.iter()
            .all(|end| end.peer.running() && end.tick() >= 60)
    });
    let token = b.peer.token().expect("the welcome gave the seat's token");
    // `b`'s player opens a new connection with the token while the relay still holds the
    // old one: it is ended, and the seat is given again.
    let mut back = again.end(1, "ben", 24, two(), token);
    assert!(again.welcome(&mut [&mut back])[0], "{:#?}", again.said);
    again.until(&mut [&mut a, &mut b, &mut back], |_, ends| {
        matches!(ends[1].peer.phase(), Phase::Refused(_))
    });
    let why = b.peer.ended().unwrap().to_string();
    assert!(
        why.contains("took the seat again") && !why.contains(&token.to_string()),
        "{why}"
    );
    assert!(
        again
            .said
            .iter()
            .any(|line| line.contains("Peer 1's holder came back with the seat's token")),
        "{:#?}",
        again.said
    );
    assert_eq!(again.relay.stats().superseded, 1);
    assert_eq!(again.relay.stats().refused, 0, "{:#?}", again.said);
    assert!(
        a.events
            .iter()
            .any(|event| matches!(event, PeerEvent::Left { seat: 1 }))
    );
    // The new holder plays; the old connection is closed and counts no more.
    drop(b);
    again.until(&mut [&mut a, &mut back], |_, ends| {
        ends.iter().all(|end| {
            end.peer.running()
                && end.state()["confirmed_tick"]
                    .as_u64()
                    .is_some_and(|tick| tick >= again_end())
        })
    });
    for (who, end) in [("a", &a), ("back", &back)] {
        let state = end.state();
        assert_eq!(state["desync"], Value::Null, "{who}: {state}");
        assert_eq!(state["phase"], "running", "{who}: {state}");
        assert_eq!(state["relay"]["bad_frames"], 0, "{who}: {state}");
        assert_eq!(end.tick(), again_end(), "{who}");
        end.refused_nothing(who);
    }
    assert_eq!(
        Again::hash_at_end(&mut a, again_end()),
        Again::hash_at_end(&mut back, again_end())
    );
    assert_eq!(back.state()["epoch"], 2);
    assert_eq!(a.state()["links"][1]["epoch"], 2);
    assert_eq!(again.relay.state_json()["peers"][1]["held"]["takings"], 2);
    again.token_in_nothing(&[&mut a, &mut back], token);
}

/// What every refusal of another protocol version says: that the versions differ, this
/// build's, the other's (`theirs`) and what to do.
fn assert_version_sentence(reason: &str, theirs: &str) {
    use gamecraft_net::PROTOCOL_VERSION;
    assert!(reason.contains("the protocol version differs"), "{reason}");
    assert!(
        reason.contains(&format!("protocol {PROTOCOL_VERSION}")),
        "{reason}"
    );
    assert!(reason.contains(theirs), "{reason}");
    assert!(
        reason.contains("run the same version on every window and the relay"),
        "{reason}"
    );
}

/// The card, the hello and the welcome say the protocol version the build speaks. A hello
/// of another version is refused by the relay before it is seated, with a sentence naming
/// both versions and what to do; a hello without the field is one of a build older than it,
/// and is refused the same way (its version reads as none). Until 2026-12-30 none of the
/// three said it: windows of one version at a relay of another were both seated, sent 2400
/// packets each and received none, counted as bad at the relay only, and stood for ever.
#[test]
fn a_hello_of_another_protocol_version_or_of_an_older_build_is_refused_with_a_sentence() {
    use gamecraft_net::relay::Message;
    use gamecraft_net::{PROTOCOL_VERSION, engine, fingerprint};

    let world = walkers();
    let mut relay = Relay::bind("127.0.0.1:0", 2, &world).unwrap();
    relay.start_wait(20);
    let mut said = Vec::new();
    let now = 1;
    let newer = PROTOCOL_VERSION.wrapping_add(1);
    // Two hellos, as two builds of other versions write them: one of the version after this
    // one's, one of a build before the field said anything (without it).
    let hello_of = |protocol: Option<u8>| {
        let mut hello = json!({
            "type": "hello",
            "engine": engine(),
            "fingerprint": fingerprint(&world),
            "seat": 1,
            "peers": 2,
            "input_delay_ticks": 2,
            "entities": null,
            "name": "other",
        });
        if let Some(protocol) = protocol {
            hello["protocol"] = json!(protocol);
        }
        hello.to_string().into_bytes()
    };
    let mut refusals = Vec::new();
    // What the cards said of the version, asserted once the refusals are (the behaviour
    // first).
    let mut card_versions = Vec::new();
    for (which, theirs, protocol) in [
        ("newer", format!("and the peer {newer};"), Some(newer)),
        (
            "older",
            "and the peer an older one that does not say its version".to_string(),
            None,
        ),
    ] {
        let mut rogue = SocketLink::connect(&relay.url(), 6).unwrap();
        let by = std::time::Instant::now() + std::time::Duration::from_secs(30);
        // The relay's card comes first, and names its version.
        let card = loop {
            for event in relay.pump(now) {
                said.push(event.line());
            }
            if let Some(frame) = rogue.receive(now) {
                break serde_json::from_slice::<Value>(&frame).expect("the card is JSON");
            }
            assert!(
                std::time::Instant::now() < by,
                "the card did not come within 30 s: {said:#?}"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        card_versions.push(card["protocol"].clone());
        let _ = rogue.send(now, hello_of(protocol));
        let mut got = Vec::new();
        loop {
            for event in relay.pump(now) {
                said.push(event.line());
            }
            if let Some(frame) = rogue.receive(now) {
                got.push(frame);
            }
            if rogue.closed()
                && got
                    .iter()
                    .any(|frame| matches!(Message::decode(frame), Ok(Message::Refused { .. })))
            {
                break;
            }
            assert!(
                std::time::Instant::now() < by,
                "the {which} build's hello was not refused within 30 s: relay {}, said {said:#?}",
                relay.state_json()
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        refusals.push((which, theirs, got));
    }
    for (at, (which, theirs, got)) in refusals.iter().enumerate() {
        let reason = got
            .iter()
            .filter_map(|frame| match Message::decode(frame) {
                Ok(Message::Refused { reason }) => Some(reason),
                _ => None,
            })
            .next()
            .unwrap_or_else(|| panic!("no refusal reached the {which} build: {said:#?}"));
        assert_version_sentence(&reason, theirs);
        let line = said
            .iter()
            .find(|line| line.contains("was refused") && line.contains(theirs.as_str()))
            .unwrap_or_else(|| panic!("{which}: the relay did not say it: {said:#?}"));
        assert!(line.contains("the protocol version differs"), "{line}");
        assert_eq!(
            card_versions[at],
            json!(PROTOCOL_VERSION),
            "the card names the relay's version"
        );
    }
    let state = relay.state_json();
    assert_eq!(state["refused"], 2, "{state}");
    // The hellos were read as messages and refused for what they said, not as bad frames.
    assert_eq!(state["bad_packets"], 0, "{state}");
    assert_eq!(state["protocol"], PROTOCOL_VERSION, "{state}");
    assert_eq!(state["peers"][1]["state"], "absent", "{state}");
}

/// A seated peer of which every frame is bad is ended with a reason after a named number of
/// frames, never left standing: the others are told it left, and play on. A good frame in
/// between starts the count over, so one bad packet among good ones ends nobody (the
/// hostile-frames test sends one bad frame between quiet packets, and its rogue is refused
/// for its second hello only). Until 2026-12-30 the relay counted the bad frames and went
/// on for ever.
#[test]
fn a_seated_peer_whose_every_frame_is_bad_is_ended_with_a_reason_after_sixty_frames() {
    use gamecraft_engine::rollback::PeerPacket;
    use gamecraft_net::relay::{BAD_FRAMES_IN_A_ROW, Message};
    use gamecraft_net::{engine, fingerprint};

    let world = walkers();
    let mut relay = Relay::bind("127.0.0.1:0", 3, &world).unwrap();
    relay.start_wait(20);
    let mut rogue = SocketLink::connect(&relay.url(), 5).unwrap();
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
                token: 0,
                protocol: gamecraft_net::PROTOCOL_VERSION,
            }
            .encode()
            .unwrap(),
        )
        .unwrap();
    let mut a = End::connect(&relay, &world, 0, "ana", 1);
    // The mixed rounds step this peer past the harness's end tick: it goes on here.
    a.end = 1_000;
    // Both are seated before the start, with the relay's clock still (as the hostile-frames
    // test does).
    let mut said: Vec<String> = Vec::new();
    let seated_by = std::time::Instant::now();
    let mut now = 0;
    while !(said.iter().any(|line| line.contains("(`rogue`) is seated"))
        && said.iter().any(|line| line.contains("(`peer0`) is seated")))
    {
        std::thread::sleep(std::time::Duration::from_millis(1));
        a.frame(now);
        for event in relay.pump(now) {
            said.push(format!("now {now}: {}", event.line()));
        }
        assert!(
            seated_by.elapsed() < std::time::Duration::from_secs(20),
            "both were not seated: {said:#?}"
        );
    }
    let quiet = |tick: u64| {
        Message::To {
            seat: 0,
            packet: PeerPacket {
                tick,
                epoch: 1,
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
                holders: 2,
            },
        }
        .encode()
        .unwrap()
    };
    let bad = [
        vec![0xff, 0x00, 0x7f, 0x80, 0x01],
        br#"{"type": "nope", "x": 1}"#.to_vec(),
        br#"{"type": "start", "tick": 0}"#.to_vec(),
    ];
    // What the relay read of the rogue.
    let read_of_rogue = |relay: &Relay| {
        relay.state_json()["peers"][1]["counted"]["packets_received"]
            .as_u64()
            .unwrap_or(0)
    };
    // The session runs once the relay said start: the clock goes on.
    let runs_by = std::time::Instant::now();
    while !a.peer.running() {
        now += 1;
        a.frame(now);
        for event in relay.pump(now) {
            said.push(format!("now {now}: {}", event.line()));
        }
        let _ = rogue.receive(now);
        assert!(
            runs_by.elapsed() < std::time::Duration::from_secs(30),
            "the session did not start: {}",
            a.state()
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    // A bad frame before a good one, three times as many rounds as the bound: the count
    // starts over at every good frame, and nobody is ended (what the relay said of the run
    // is kept and asserted once the end came: the behaviour first).
    let rounds = 3 * BAD_FRAMES_IN_A_ROW;
    let mixed_by = std::time::Instant::now();
    let mut in_a_row = Vec::new();
    for _ in 0..rounds {
        let tick = a.tick();
        // The bad frame first, the good one after it: the run the relay keeps is 0 at the
        // end of every round.
        let _ = rogue.send(now, bad[usize::try_from(tick % 3).unwrap_or(0)].clone());
        let _ = rogue.send(now, quiet(tick));
        let read = read_of_rogue(&relay) + 2;
        loop {
            now += 1;
            a.frame(now);
            for event in relay.pump(now) {
                said.push(format!("now {now}: {}", event.line()));
            }
            if read_of_rogue(&relay) >= read {
                in_a_row.push(relay.state_json()["peers"][1]["bad_in_a_row"].clone());
                break;
            }
            assert!(
                mixed_by.elapsed() < std::time::Duration::from_secs(60),
                "the relay did not read the rogue's frames in time: {said:#?}"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    let state = relay.state_json();
    assert_eq!(state["refused"], 0, "{state}");
    assert_eq!(state["peers"][1]["state"], "present", "{state}");
    assert!(
        state["bad_packets"].as_u64().unwrap() >= rounds,
        "the bad frames were counted: {state}"
    );
    assert!(a.peer.ended().is_none(), "{}", a.state());
    // Then only bad frames: the relay ends the connection with a sentence after exactly
    // the named number of them.
    let bad_before = relay.stats().bad_packets;
    let ended_by = std::time::Instant::now();
    let mut got = Vec::new();
    let mut sent = 0;
    loop {
        now += 1;
        if relay.state_json()["peers"][1]["state"] == "present" {
            let _ = rogue.send(now, bad[usize::try_from(sent % 3).unwrap_or(0)].clone());
            sent += 1;
        }
        a.frame(now);
        for event in relay.pump(now) {
            said.push(format!("now {now}: {}", event.line()));
        }
        if let Some(frame) = rogue.receive(now) {
            got.push(frame);
        }
        if rogue.closed()
            && got
                .iter()
                .any(|frame| matches!(Message::decode(frame), Ok(Message::Refused { .. })))
        {
            break;
        }
        assert!(
            ended_by.elapsed() < std::time::Duration::from_secs(30),
            "the rogue sent {sent} bad frames and was not ended: relay {}, said {said:#?}",
            relay.state_json()
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let reason = got
        .iter()
        .filter_map(|frame| match Message::decode(frame) {
            Ok(Message::Refused { reason }) => Some(reason),
            _ => None,
        })
        .next()
        .expect("the refusal reached the rogue");
    assert!(
        reason.contains(&format!(
            "cannot read the last {BAD_FRAMES_IN_A_ROW} messages of this player"
        )) && reason.contains("run the same version on every window and the relay"),
        "{reason}"
    );
    let read = relay.stats().bad_packets - bad_before;
    assert_eq!(
        read, BAD_FRAMES_IN_A_ROW,
        "ended after the named number of bad frames in a row, not {read}"
    );
    // The mixed rounds before: the run was 0 at the end of every one (the good frame started
    // the count over), so nobody was ended for them.
    assert!(
        in_a_row.iter().all(|seen| seen == 0),
        "a bad frame among good ones was counted a run: {in_a_row:?}"
    );
    let state = relay.state_json();
    assert_eq!(state["refused"], 1, "{state}");
    assert_eq!(state["peers"][1]["state"], "absent", "{state}");
    assert!(
        said.iter().any(|line| line.contains("Peer 1 was refused: ")
            && line.contains("run the same version on every window and the relay")),
        "{said:#?}"
    );
    // The other peer was told the rogue left, and plays on.
    let left_by = std::time::Instant::now();
    while a.state()["links"][1]["left"] != true {
        now += 1;
        a.frame(now);
        assert!(
            left_by.elapsed() < std::time::Duration::from_secs(10),
            "the other peer was not told the rogue left: {}",
            a.state()
        );
    }
    let before = a.tick();
    let plays_by = std::time::Instant::now();
    while a.tick() < before + 10 {
        now += 1;
        a.frame(now);
        for event in relay.pump(now) {
            said.push(format!("now {now}: {}", event.line()));
        }
        assert!(
            plays_by.elapsed() < std::time::Duration::from_secs(10),
            "the other peer did not play on: {}",
            a.state()
        );
    }
    assert_eq!(a.state()["phase"], "running", "{}", a.state());
    a.refused_nothing("a");
}
