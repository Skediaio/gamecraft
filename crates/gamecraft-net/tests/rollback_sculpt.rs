//! A sculpt over the peer mode (`docs/design/rollback.md`): a rule of the world raises the
//! ground under two characters at a tick, inside the tick, as every peer runs it; the ticks
//! after it are stepped again when an input comes late; and the peers end on one hash, the
//! hash of one session alone replaying the log of what they stepped. A game master's
//! `terrain.sculpt` is refused by a session of peers at the host's level (the gate), so a
//! sculpt travels there only as a command record of the world, which every peer replays alike;
//! this is the proof that it does, to the bit, across rollbacks.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use std::cell::RefCell;
use std::rc::Rc;

use gamecraft_engine::Session;
use gamecraft_engine::rollback::RollbackSettings;
use gamecraft_net::{Duplex, Link, Loopback, Peer, Profile};
use gamecraft_world::{Character, Component, EntityDraft, EntityId, Step, Trigger, When, World};
use serde_json::{Value, json};

/// When the rule raises the ground: seconds of simulated time, well after the start, so that
/// the ticks after it are stepped on predictions of the other's records.
const AT_S: f64 = 2.5;
/// The ticks every run steps to.
const TICKS: u64 = 330;
/// The input delay every run uses, ticks.
const DELAY: u8 = 2;

/// The example valley with a second character, `Walker`, two metres east of the `Scout`, and
/// a rule that raises the ground under both by a metre, four metres in radius, once, when
/// the simulation has run [`AT_S`] seconds.
fn sculpted() -> World {
    let mut world = gamecraft_engine::example_world();
    world
        .add_entity(EntityDraft {
            name: "Walker".into(),
            position: [2.0, 0.0, 0.0],
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    world.triggers.push(Trigger {
        id: "lift".into(),
        when: When::Time { at_s: AT_S },
        condition: None,
        actions: vec![Step {
            command: "terrain.sculpt".into(),
            params: json!({"op": "raise", "center": [0, 0], "radius_m": 4, "strength_m": 1}),
        }],
        once: true,
        enabled: true,
    });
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
        peers: 2,
        input_delay_ticks: DELAY,
        ..RollbackSettings::default()
    }
}

/// A link that forwards to a loopback.
#[derive(Clone, Debug)]
struct Shared(Rc<RefCell<Loopback>>);

impl Shared {
    fn new(profile: Profile, seed: u64) -> Shared {
        Shared(Rc::new(RefCell::new(Loopback::new(profile, seed))))
    }
}

impl Link for Shared {
    fn send(&mut self, now: u64, frame: Vec<u8>) -> Result<(), gamecraft_net::NetError> {
        self.0.borrow_mut().send(now, frame)
    }

    fn receive(&mut self, now: u64) -> Option<Vec<u8>> {
        self.0.borrow_mut().receive(now)
    }
}

/// Two peers over two links: `a` plays the scout, which stands where it is; `b` the walker,
/// whose record changes every frame.
struct Pair {
    a: Peer,
    b: Peer,
    now: u64,
    scout: EntityId,
    walker: EntityId,
}

fn pair(world: &World, profile: Profile, seed: u64) -> Pair {
    let mut a = Peer::new(playing(world), settings(), 0, None).unwrap();
    let mut b = Peer::new(playing(world), settings(), 1, None).unwrap();
    // One loopback each way, as the two one-way halves of a connection.
    let to_b = Shared::new(profile, seed);
    let to_a = Shared::new(profile, seed + 1);
    a.connect(
        1,
        Box::new(Duplex::new(Box::new(to_b.clone()), Box::new(to_a.clone()))),
        None,
    )
    .unwrap();
    b.connect(
        0,
        Box::new(Duplex::new(Box::new(to_a.clone()), Box::new(to_b.clone()))),
        None,
    )
    .unwrap();
    let scout = a.session().rollback().unwrap().own()[0];
    let walker = b.session().rollback().unwrap().own()[0];
    Pair {
        a,
        b,
        now: 0,
        scout,
        walker,
    }
}

/// The walker's record at the frame `at` of a run: it sways as it walks north-east, away
/// from the scout, changing its footing every frame (a record that changes is the only one a
/// peer sends).
fn walker_record(at: u64) -> Value {
    json!({"forward": 0.5, "right": if at.is_multiple_of(2) { 1.0 } else { 0.75 }})
}

/// One frame of both peers: the walker's record (only for a peer that steps), a frame each
/// (`a` first). A peer that does not step only reads its link. A step that waits for the other
/// peer is not an error of the run: that peer stands still a frame, as its host would, and
/// catches up later.
fn frame(p: &mut Pair, step_a: bool, step_b: bool) {
    if step_b {
        let mut input = walker_record(p.now + 1);
        input["entity"] = json!(p.walker.0);
        let refused = |e: &gamecraft_engine::CommandError| {
            e.to_string()
                .contains("behind the present of the others and catches up first")
        };
        if let Err(e) = p.b.session_mut().run("sim.input", &input) {
            assert!(refused(&e), "b: {e}");
        }
    }
    p.now += 1;
    let waiting = |e: &gamecraft_engine::CommandError| e.to_string().contains("waits for");
    if step_a {
        if let Err(e) = p.a.frame(p.now) {
            assert!(waiting(&e), "a: {e}");
        }
    } else {
        // A step of no tick reads the link and settles what it holds, and steps nothing.
        p.a.read(p.now);
        p.a.session_mut()
            .run("sim.step", &json!({"ticks": 0}))
            .unwrap();
    }
    if step_b {
        if let Err(e) = p.b.frame(p.now) {
            assert!(waiting(&e), "b: {e}");
        }
    } else {
        p.b.read(p.now);
        p.b.session_mut()
            .run("sim.step", &json!({"ticks": 0}))
            .unwrap();
    }
}

fn counted(peer: &Peer, name: &str) -> u64 {
    peer.state()
        .unwrap()
        .get(name)
        .and_then(Value::as_u64)
        .unwrap()
}

/// Reads on until both peers confirmed the tick `ticks` (the last ticks of a run are stepped
/// on a prediction; only a confirmed tick is one every peer must agree on).
fn settle(p: &mut Pair, ticks: u64) {
    let confirmed = |peer: &Peer| counted(peer, "confirmed_tick");
    while confirmed(&p.a) < ticks || confirmed(&p.b) < ticks {
        frame(p, false, false);
        assert!(p.now < ticks * 8, "the last ticks are not confirmed");
    }
}

/// Runs both peers to the tick `TICKS`, then until both confirmed it.
fn run(p: &mut Pair) {
    while p.a.tick() < TICKS || p.b.tick() < TICKS {
        frame(p, p.a.tick() < TICKS, p.b.tick() < TICKS);
        assert!(p.now < TICKS * 4, "the peers do not catch up");
    }
    settle(p, TICKS);
}

/// A session alone over `world` that steps the records a peer's log holds, at the tick it
/// stepped them: two peers that stepped the same records end on this hash.
fn reference_of_log(
    world: &World,
    log: &[gamecraft_engine::rollback::TickInputs],
    ticks: u64,
) -> Session {
    let mut s = playing(world);
    for tick in 1..=ticks {
        for changes in log.iter().filter(|changes| changes.tick == tick) {
            for record in &changes.records {
                // The script's fields (`sim.input` takes no `stance_height` and the like).
                let all = serde_json::to_value(&record.input).unwrap();
                let mut input = serde_json::Map::new();
                for field in ["forward", "right", "run", "jump"] {
                    input.insert(field.into(), all[field].clone());
                }
                input.insert("entity".into(), json!(record.entity.0));
                s.run("sim.input", &Value::Object(input)).unwrap();
            }
        }
        s.run("sim.step", &json!({"ticks": 1})).unwrap();
    }
    s
}

fn hash_of(session: &mut Session) -> String {
    session
        .run("sim.state", &Value::Null)
        .unwrap()
        .get("hash")
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned()
}

fn ground(session: &mut Session) -> f64 {
    let answer = session
        .run("query.ground_height", &json!({"x": 0, "z": 0}))
        .unwrap();
    answer["height_m"].as_f64().unwrap()
}

/// The links: the LAN, and the internet with its jitter; the second with a packet in twenty
/// lost and the third without loss. Seven ticks of latency, one of jitter and a lost packet
/// sent again the frame after stand at the edge of the window of eight ticks: a record that
/// comes back beyond it is not stepped again and the peers part, as the design says (a desync
/// is final: `docs/design/rollback.md`), so that profile is not among these; the tests of
/// `rollback.rs` run it for their shorter runs.
fn profiles() -> Vec<(&'static str, Profile)> {
    vec![
        (
            "0 ms",
            Profile {
                latency_ticks: 0,
                jitter_ticks: 0,
                loss_per_mille: 0,
                duplicate_per_mille: 0,
            },
        ),
        (
            "60 ms, 5 % lost",
            Profile {
                latency_ticks: 3,
                jitter_ticks: 1,
                loss_per_mille: 50,
                duplicate_per_mille: 0,
            },
        ),
        (
            "120 ms, no loss",
            Profile {
                latency_ticks: 7,
                jitter_ticks: 1,
                loss_per_mille: 0,
                duplicate_per_mille: 0,
            },
        ),
    ]
}

#[test]
fn two_peers_sculpt_the_same_ground_across_rollbacks_and_end_on_one_hash() {
    let world = sculpted();
    let before = ground(&mut playing(&world));
    for (name, profile) in profiles() {
        for seed in [1_u64, 2, 3] {
            let label = format!("{name}, seed {seed}");
            let mut p = pair(&world, profile, seed);
            run(&mut p);
            // The oracle is the log of what they stepped: over a link that loses packets a
            // peer may wait by the pace, and hold a record a frame later than the script.
            let log = p.a.session().rollback().unwrap().log_since(1);
            let want = hash_of(&mut reference_of_log(&world, &log, TICKS));
            assert_eq!(p.a.tick(), TICKS, "{label}");
            assert_eq!(p.b.tick(), TICKS, "{label}");
            let hash_a = hash_of(p.a.session_mut());
            let hash_b = hash_of(p.b.session_mut());
            assert_eq!(
                hash_a, want,
                "{label}: a sculpted otherwise than its records say"
            );
            assert_eq!(hash_b, want, "{label}: b sculpted otherwise than a");
            for (who, peer) in [("a", &p.a), ("b", &p.b)] {
                let state = peer.state().unwrap();
                assert!(state["desync"].is_null(), "{label}, {who}: {state}");
                assert_eq!(
                    counted(peer, "hash_checks"),
                    counted(peer, "hash_matched"),
                    "{label}, {who}"
                );
                assert!(counted(peer, "hash_checks") > 100, "{label}, {who}");
                assert_eq!(counted(peer, "bad_packets"), 0, "{label}, {who}");
            }
            // The rule ran once on each, inside its tick: the ground rose a metre where it
            // stood, and the scout with it.
            let (top_a, top_b) = (ground(p.a.session_mut()), ground(p.b.session_mut()));
            for (who, top) in [("a", top_a), ("b", top_b)] {
                assert!(
                    (top - (before + 1.0)).abs() < 1e-5,
                    "{label}, {who}: the ground is {top}, was {before}"
                );
            }
            let stands = |peer: &Peer| {
                peer.session()
                    .current_world()
                    .entity(p.scout)
                    .map(|entity| entity.position[1])
                    .unwrap()
            };
            for (who, peer) in [("a", &p.a), ("b", &p.b)] {
                let y = stands(peer);
                assert!(
                    (y - top_a).abs() < 1e-3,
                    "{label}, {who}: the scout stands at {y}, the ground at {top_a}"
                );
            }
            eprintln!(
                "rollback sculpt {label}: the ground {before:.3} to {top_a:.3} m, hash {hash_a}; \
                 a rolled back {} ticks of {} inputs late and stepped {} again, b {} of {} and \
                 {}; the log holds {} records",
                counted(&p.a, "rollbacks"),
                counted(&p.a, "late_inputs"),
                counted(&p.a, "resimulated_ticks"),
                counted(&p.b, "rollbacks"),
                counted(&p.b, "late_inputs"),
                counted(&p.b, "resimulated_ticks"),
                log.iter()
                    .map(|changes| changes.records.len())
                    .sum::<usize>()
            );
            if profile.latency_ticks == 0 {
                assert_eq!(counted(&p.a, "rollbacks"), 0, "{label}: a");
                assert_eq!(counted(&p.b, "rollbacks"), 0, "{label}: b");
            } else {
                // Latency against two of delay: the walker's every record is late on the
                // scout's peer, so most frames are stepped on a prediction and stepped
                // again, with the ground the rule raised. The scout gives no record, so the
                // walker's peer never resimulates.
                assert!(
                    counted(&p.a, "rollbacks") > 60,
                    "{label}: a: {}",
                    p.a.state().unwrap()
                );
                assert!(counted(&p.a, "resimulated_ticks") > 300, "{label}: a");
                assert_eq!(counted(&p.b, "rollbacks"), 0, "{label}: b");
            }
        }
    }
}
