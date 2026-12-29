//! Two peers of a small session in one process, over the loopback, with time as data
//! (`docs/design/rollback.md`). The oracle of every run is an equality: the state hash the
//! peers end on is the hash of one session that plays both characters with the same records
//! (`gamecraft-wasmcheck` pins the hashes natively and as wasm).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use gamecraft_engine::rollback::RollbackSettings;
use gamecraft_engine::{Session, example_world};
use gamecraft_net::{Counters, Duplex, Link, Loopback, Peer, Profile};
use gamecraft_sim::{copied_elements, sim_copies};
use gamecraft_world::{Character, Component, EntityDraft, EntityId, World};
use serde_json::{Value, json};

/// The example world with a second character, `Walker`, two metres east of the `Scout`.
fn two_characters() -> World {
    let mut world = example_world();
    world
        .add_entity(EntityDraft {
            name: "Walker".into(),
            position: [2.0, 0.0, 0.0],
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    world
}

fn playing() -> Session {
    let mut session = Session::new(two_characters());
    session.run("sim.start", &Value::Null).unwrap();
    session
}

fn settings(delay: u8) -> RollbackSettings {
    RollbackSettings {
        input_delay_ticks: delay,
        ..RollbackSettings::default()
    }
}

/// A link that forwards to a loopback and lets the test put frames in by hand.
#[derive(Clone, Debug)]
struct Inject {
    inner: Loopback,
    extra: VecDeque<Vec<u8>>,
}

impl Link for Inject {
    fn send(&mut self, now: u64, frame: Vec<u8>) -> Result<(), gamecraft_net::NetError> {
        self.inner.send(now, frame)
    }

    fn receive(&mut self, now: u64) -> Option<Vec<u8>> {
        self.extra.pop_front().or_else(|| self.inner.receive(now))
    }
}

/// A link shared between a peer (which sends over it) and the test (which reads what the
/// other peer sent, and puts frames in).
#[derive(Clone, Debug)]
struct Shared(Rc<RefCell<Inject>>);

impl Shared {
    fn new(profile: Profile, seed: u64) -> Shared {
        Shared(Rc::new(RefCell::new(Inject {
            inner: Loopback::new(profile, seed),
            extra: VecDeque::new(),
        })))
    }

    /// Puts `frame` on the link, to be read before what arrived over the loopback.
    fn put(&self, frame: Vec<u8>) {
        self.0.borrow_mut().extra.push_back(frame);
    }

    /// What arrived over the loopback by `now`.
    fn receive(&self, now: u64) -> Option<Vec<u8>> {
        self.0.borrow_mut().inner.receive(now)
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

/// Two peers over two links, and the tick the frame runs at.
struct Pair {
    a: Peer,
    b: Peer,
    now: u64,
    scout: EntityId,
    walker: EntityId,
    /// The link to `a` (over which `b` sends), for frames the test puts in by hand.
    to_a: Shared,
    /// The link to `b` (over which `a` sends), to see what `a` sent.
    to_b: Shared,
}

impl Pair {
    /// Puts `frame` on the link to `a`, to be read before what `b` sent.
    fn put_to_a(&self, frame: Vec<u8>) {
        self.to_a.put(frame);
    }

    /// What `b` sent to `a` that arrived by now, taken off the link.
    fn take_from_b(&self, now: u64) -> Option<Vec<u8>> {
        self.to_a.receive(now)
    }
}

fn pair(profile: Profile, delay: u8, seed: u64) -> Pair {
    let mut a = Peer::new(playing(), settings(delay), 0, None).unwrap();
    let mut b = Peer::new(playing(), settings(delay), 1, None).unwrap();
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
        to_a,
        to_b,
    }
}

/// The record the scout's peer sends at frame `at`, and that of the walker's peer (`None`
/// before frame 5): the scout walks north and runs every seventh frame, the walker walks
/// north-west from frame 5, changing its footing every frame (a record that changes is the
/// only one a peer sends), and jumps at frame 10.
fn records(at: u64) -> (Value, Option<Value>) {
    let a = json!({"forward": 1, "run": at.is_multiple_of(7)});
    let b = if at < 5 {
        None
    } else if at == 10 {
        Some(json!({"forward": 1, "right": -1, "jump": true}))
    } else {
        Some(json!({"forward": 0.5, "right": if at.is_multiple_of(2) { -1.0 } else { -0.75 }}))
    };
    (a, b)
}

/// The input delay every run of these tests uses.
const DELAY: u64 = 2;

/// A session alone that plays both characters with the records of `inputs`: a record sent at
/// frame `at` is for tick `at + DELAY` (the peers queue it so), so it is stored at frame
/// `at + DELAY`, the frame that steps that tick.
fn reference(inputs: &[(u64, char, Value)], frames: u64) -> Session {
    let mut s = playing();
    let ids: Vec<EntityId> = s
        .live()
        .unwrap()
        .world()
        .entities()
        .filter(|entity| entity.character().is_some() && entity.parent.is_none())
        .map(|entity| entity.id)
        .collect();
    for frame in 1..=frames {
        for (at, who, input) in inputs {
            if *at + DELAY == frame {
                let mut input = input.clone();
                input["entity"] = json!(if *who == 'a' { ids[0] } else { ids[1] }.0);
                s.run("sim.input", &input).unwrap();
            }
        }
        s.run("sim.step", &json!({"ticks": 1})).unwrap();
    }
    s
}

/// A session alone that steps the records a peer's log holds (`log_since`): what it stepped
/// each confirmed tick with, at the tick it stepped them. A peer that waits by the pace
/// samples the tick its host aims at again, so its records are not the script's per frame
/// but its last samples; two peers that stepped the same records end on this hash.
fn reference_of_log(log: &[gamecraft_engine::rollback::TickInputs], ticks: u64) -> Session {
    let mut s = playing();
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

fn hash_of_peer(peer: &mut Peer) -> String {
    hash_of(peer.session_mut())
}

fn counted(peer: &Peer, name: &str) -> u64 {
    peer.state()
        .unwrap()
        .get(name)
        .and_then(Value::as_u64)
        .unwrap()
}

/// One frame of both peers: a record each (for the character each plays, only for a peer
/// that steps), a frame each (`a` first). A peer that does not step only reads its link. A
/// step that waits for the other peer is not an error of the run: that peer stands still a
/// frame, as its host would, and catches up later.
fn frame(p: &mut Pair, input_a: Option<Value>, input_b: Option<Value>, step_a: bool, step_b: bool) {
    // A peer that stands more than two behind the present has its input refused and catches
    // up first (it gives the empty record for those ticks, and says so): over a link that
    // delivers in bursts that happens to the one that waited, for a frame.
    let refused = |e: &gamecraft_engine::CommandError| {
        e.to_string()
            .contains("behind the present of the others and catches up first")
    };
    if let (Some(input), true) = (input_a, step_a) {
        let mut input = input;
        input["entity"] = json!(p.scout.0);
        if let Err(e) = p.a.session_mut().run("sim.input", &input) {
            assert!(refused(&e), "a: {e}");
        }
    }
    if let (Some(input), true) = (input_b, step_b) {
        let mut input = input;
        input["entity"] = json!(p.walker.0);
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
        // What a host's `after_tick` does: the packets the step built go out. A cut packet
        // vouches only through its last record, so the next one begins where the other
        // acknowledged: without this the acknowledgement never came, the packets were cut at
        // the same tick every frame, and the last tick was never confirmed (2026-12-29).
        p.a.write(p.now).unwrap();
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
        p.b.write(p.now).unwrap();
    }
}

/// Reads on until both peers confirmed the tick `ticks` (the last ticks of a run are stepped
/// on a prediction; only a confirmed tick is one every peer must agree on).
fn settle(p: &mut Pair, ticks: u64) {
    let confirmed = |peer: &Peer| counted(peer, "confirmed_tick");
    while confirmed(&p.a) < ticks || confirmed(&p.b) < ticks {
        frame(p, None, None, false, false);
        assert!(
            p.now < ticks * 8,
            "the last ticks are not confirmed; a {:?} b {:?}",
            p.a.session().rollback().map(|r| r.json()),
            p.b.session().rollback().map(|r| r.json())
        );
    }
}

fn script(frames: u64) -> Vec<(u64, char, Value)> {
    let mut inputs = Vec::new();
    for at in 1..=frames {
        let (a, b) = records(at);
        inputs.push((at, 'a', a));
        if let Some(b) = b {
            inputs.push((at, 'b', b));
        }
    }
    inputs
}

/// Runs the script of `ticks` ticks on both peers, until both stepped them: the records of
/// frame `at` while `at` is at most `ticks`, then frames without records until the peer that
/// waited has caught up (nothing is queued for a tick beyond `ticks`, so none steps further).
fn run(p: &mut Pair, ticks: u64) {
    let mut at = 0;
    while p.a.tick() < ticks || p.b.tick() < ticks {
        at += 1;
        let (a, b) = if at <= ticks {
            let (a, b) = records(at);
            (Some(a), b)
        } else {
            (None, None)
        };
        // A peer that stepped them all steps no further.
        let step_a = p.a.tick() < ticks;
        let step_b = p.b.tick() < ticks;
        frame(p, a, b, step_a, step_b);
        assert!(at < ticks * 4, "the peers do not catch up");
    }
    settle(p, ticks);
}

/// The link of the LAN and of the internet: no latency, and 120 ms with a tick of jitter and
/// five frames in a hundred lost.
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
            "120 ms, 5 % lost",
            Profile {
                latency_ticks: 7,
                jitter_ticks: 1,
                loss_per_mille: 50,
                duplicate_per_mille: 0,
            },
        ),
    ]
}

#[test]
fn two_peers_over_a_loopback_end_on_the_hash_of_one_session_playing_both() {
    for (name, profile) in profiles() {
        for seed in [1_u64, 2, 3] {
            let mut p = pair(profile, 2, seed);
            run(&mut p, 120);
            // The oracle is the log of what they stepped: over a link that loses packets a
            // peer may wait by the pace, and sample the tick its host aims at again.
            let log = p.a.session().rollback().unwrap().log_since(1);
            let mut expected = reference_of_log(&log, 120);
            let want = hash_of(&mut expected);
            assert_eq!(p.a.tick(), 120, "{name}, seed {seed}");
            assert_eq!(p.b.tick(), 120, "{name}, seed {seed}");
            assert_eq!(hash_of_peer(&mut p.a), want, "{name}, seed {seed}: a");
            assert_eq!(hash_of_peer(&mut p.b), want, "{name}, seed {seed}: b");
            for (who, peer) in [("a", &p.a), ("b", &p.b)] {
                let state = peer.state().unwrap();
                assert!(
                    state["desync"].is_null(),
                    "{name}, seed {seed}, {who}: {state}"
                );
                assert_eq!(
                    counted(peer, "hash_checks"),
                    counted(peer, "hash_matched"),
                    "{name}, seed {seed}, {who}"
                );
                assert!(
                    counted(peer, "hash_checks") > 100,
                    "{name}, seed {seed}, {who}"
                );
                assert_eq!(counted(peer, "bad_packets"), 0, "{name}, {who}");
            }
            if profile.latency_ticks == 0 {
                assert_eq!(counted(&p.a, "rollbacks"), 0, "{name}, seed {seed}");
                assert_eq!(counted(&p.b, "rollbacks"), 0, "{name}, seed {seed}");
                assert_eq!(counted(&p.a, "predicted_ticks"), 1, "{name}, seed {seed}");
                assert_eq!(counted(&p.b, "predicted_ticks"), 0, "{name}, seed {seed}");
            } else {
                // Seven ticks of latency against two of delay: the walker's peer's every
                // record is late on the scout's (114 of 120), most frames are stepped on a
                // prediction and stepped again, and lost packets lose nothing. The scout's
                // records change every seventh frame only: fewer are late on the walker's.
                assert!(counted(&p.a, "rollbacks") > 60, "{name}, seed {seed}: a");
                assert!(counted(&p.b, "rollbacks") > 20, "{name}, seed {seed}: b");
                assert!(counted(&p.a, "late_inputs") > 100, "{name}, seed {seed}: a");
                assert!(counted(&p.b, "late_inputs") > 20, "{name}, seed {seed}: b");
                assert!(
                    counted(&p.a, "resimulated_ticks") > 300,
                    "{name}, seed {seed}: a"
                );
                assert!(
                    counted(&p.b, "resimulated_ticks") > 100,
                    "{name}, seed {seed}: b"
                );
            }
            // The links carried the packets, both ways.
            for (who, peer) in [("a", &p.a), ("b", &p.b)] {
                let other = usize::from(peer.seat() == 0);
                let counters: Vec<&Counters> = peer.counters().iter().collect();
                assert!(
                    counters[other].packets_sent > 100,
                    "{name}, seed {seed}, {who}"
                );
                assert!(
                    counters[other].bytes_sent > 1_000,
                    "{name}, seed {seed}, {who}"
                );
                assert!(
                    counters[other].packets_received > 100,
                    "{name}, seed {seed}, {who}"
                );
            }
        }
    }
}

#[test]
fn a_peer_whose_hash_differs_is_a_desync_at_that_tick() {
    let (_, profile) = profiles().remove(0);
    let mut p = pair(profile, 2, 7);
    for at in 1..=20 {
        let (a, b) = records(at);
        frame(&mut p, Some(a), b, true, true);
    }
    assert!(p.a.state().unwrap()["desync"].is_null());
    // A peer whose simulation parted from ours tells another hash of a confirmed tick: its
    // next packet says so (here the test says it in its place).
    let mut lying: gamecraft_engine::rollback::PeerPacket = {
        let frame = p.take_from_b(p.now).unwrap();
        gamecraft_net::decode(&frame).unwrap()
    };
    let tick = lying.confirmed.unwrap().tick;
    lying.confirmed.as_mut().unwrap().hash ^= 1;
    p.put_to_a(gamecraft_net::encode(&lying).unwrap());
    p.a.frame(p.now).unwrap();
    let desync = p.a.state().unwrap()["desync"].clone();
    assert_eq!(desync["peer"], 1);
    assert_eq!(desync["tick"], tick);
    assert_ne!(desync["mine"], desync["theirs"]);
    // What `relay_dig` holds every peer to at its end, red here: the peer that was lied to
    // counted a hash check that did not match, and its desync is not null.
    let state = p.a.state().unwrap();
    assert_ne!(
        state["hash_checks"], state["hash_matched"],
        "a confirmed tick hashed otherwise on a: {state}"
    );
    assert!(!state["desync"].is_null(), "a real desync is said: {state}");
    // The first difference is kept: the frames that follow do not replace it.
    for _ in 0..5 {
        let (a, b) = records(1);
        frame(&mut p, Some(a), b, true, true);
    }
    assert_eq!(p.a.state().unwrap()["desync"]["tick"], tick);
    // b itself, whose hash is the truth, saw nothing: it is a that was lied to.
    assert!(p.b.state().unwrap()["desync"].is_null());
}

#[test]
fn bytes_that_are_not_a_packet_are_counted_and_never_a_panic() {
    let (_, profile) = profiles().remove(0);
    let mut p = pair(profile, 2, 11);
    let bad: Vec<Vec<u8>> = vec![
        Vec::new(),
        b"\0\0\0".to_vec(),
        b"not json".to_vec(),
        b"{}".to_vec(),
        br#"{"tick": 1, "ack": 0, "inputs": [], "confirmed": null, "extra": 1}"#.to_vec(),
        br#"{"tick": 1, "ack": 99, "inputs": [], "confirmed": null}"#.to_vec(),
        // A record for a character the sender does not play (the scout is seat 0's own).
        br#"{"tick": 1, "ack": 0, "inputs": [{"tick": 1, "records": [{"entity": 3, "input": {"forward": 1}}]}], "confirmed": null}"#.to_vec(),
        // Says its sender is far ahead of this peer.
        br#"{"tick": 1000, "ack": 0, "inputs": [], "confirmed": null}"#.to_vec(),
        vec![b'x'; gamecraft_net::MAX_PACKET_BYTES + 1],
        (0..=255_u8).collect(),
    ];
    let inputs = script(60);
    let mut expected_bad = 0;
    let mut bad = bad.into_iter();
    let mut at = 0;
    // The first ten frames carry one bad frame each, then the run goes on to the end.
    while p.a.tick() < 60 || p.b.tick() < 60 {
        at += 1;
        let (a, b) = if at <= 60 {
            let (a, b) = records(at);
            (Some(a), b)
        } else {
            (None, None)
        };
        if let Some(bytes) = bad.next() {
            // With the tick of the moment, so that it is not stale (an old packet is ignored
            // whatever it holds).
            let bytes = String::from_utf8(bytes)
                .ok()
                .filter(|text| text.contains("\"tick\": 1,"))
                .map(|text| {
                    text.replace("\"tick\": 1,", &format!("\"tick\": {},", p.a.tick() + 1))
                });
            p.put_to_a(bytes.map_or_else(Vec::new, |text| text.into_bytes()));
            expected_bad += 1;
        }
        let step_a = p.a.tick() < 60;
        let step_b = p.b.tick() < 60;
        frame(&mut p, a, b, step_a, step_b);
        assert_eq!(counted(&p.a, "bad_packets"), expected_bad, "frame {at}");
    }
    assert_eq!(expected_bad, 10);
    let mut expected = reference(&inputs, 60);
    assert_eq!(hash_of_peer(&mut p.a), hash_of(&mut expected));
    assert_eq!(hash_of_peer(&mut p.b), hash_of(&mut expected));
    assert!(p.a.state().unwrap()["desync"].is_null());
    assert!(p.b.state().unwrap()["desync"].is_null());
}

#[test]
fn a_peer_beyond_the_window_waits_and_names_the_peer() {
    let profile = Profile {
        latency_ticks: 100,
        jitter_ticks: 0,
        loss_per_mille: 0,
        duplicate_per_mille: 0,
    };
    let mut p = pair(profile, 2, 5);
    let (a, _) = records(1);
    let mut input = a;
    input["entity"] = json!(p.scout.0);
    p.a.session_mut().run("sim.input", &input).unwrap();
    for _ in 0..8 {
        p.now += 1;
        p.a.frame(p.now).unwrap();
        // `b` keeps sending too: a hundred ticks out, nothing of it is in yet.
        p.b.frame(p.now).unwrap();
    }
    assert_eq!(p.a.tick(), 8);
    p.now += 1;
    let error = p.a.frame(p.now).unwrap_err().to_string();
    assert!(
        error.contains("waits for peer 1") && error.contains("9 of 8 ticks back"),
        "{error}"
    );
    let state = p.a.state().unwrap();
    assert_eq!(state["waiting_for"], json!([1]));
    assert_eq!(state["tick"], 8);
    // A step of no tick reads the links and waits for nobody.
    p.a.session_mut()
        .run("sim.step", &json!({"ticks": 0}))
        .unwrap();
    assert_eq!(p.a.tick(), 8);
    // The peer left: nothing waits for it.
    p.a.disconnect(1).unwrap();
    p.now += 1;
    p.a.frame(p.now).unwrap();
    assert_eq!(p.a.tick(), 9);
}

#[test]
fn frames_that_arrive_twice_or_out_of_order_are_stale_not_bad() {
    let profile = Profile {
        latency_ticks: 2,
        jitter_ticks: 3,
        loss_per_mille: 0,
        duplicate_per_mille: 400,
    };
    let mut p = pair(profile, 2, 3);
    run(&mut p, 80);
    // The oracle is the log of what they stepped: `b` waited by the pace five frames, and
    // sampled the tick its host aimed at again each time.
    let log = p.a.session().rollback().unwrap().log_since(1);
    let mut expected = reference_of_log(&log, 80);
    assert_eq!(hash_of_peer(&mut p.a), hash_of(&mut expected));
    assert_eq!(hash_of_peer(&mut p.b), hash_of(&mut expected));
    for peer in [&p.a, &p.b] {
        assert!(counted(peer, "stale_packets") > 0);
        assert_eq!(counted(peer, "bad_packets"), 0);
        assert!(peer.state().unwrap()["desync"].is_null());
    }
}

#[test]
fn a_frame_of_unchanged_input_is_a_small_packet() {
    let (_, profile) = profiles().remove(0);
    let mut p = pair(profile, 2, 1);
    // A frame of `a` alone; what it sent is looked at on the wire and put back for `b`.
    let frame_a = |p: &mut Pair| -> usize {
        let (a, _) = records(1);
        let mut input = a;
        input["entity"] = json!(p.scout.0);
        p.a.session_mut().run("sim.input", &input).unwrap();
        p.now += 1;
        p.a.frame(p.now).unwrap();
        let bytes = p.to_b.receive(p.now).unwrap();
        let decoded = gamecraft_net::decode(&bytes).unwrap();
        eprintln!(
            "{} bytes, {} ticks of records",
            bytes.len(),
            decoded.inputs.len()
        );
        p.to_b.put(bytes.clone());
        bytes.len()
    };
    let first = frame_a(&mut p);
    // Under 700 since 2026-12-29: the packet says the holders of seats its told hash stands
    // under (a dozen bytes more).
    assert!(first < 700, "{first} bytes");
    // `b` reads the first packet and acknowledges it.
    p.b.frame(p.now).unwrap();
    // The same input again: no change, so the packet carries no record once it is
    // acknowledged.
    let second = frame_a(&mut p);
    assert!(second < 220, "{second} bytes");
}

/// The long runs over the links of the internet: 120 ms (7 ticks) with a tick of jitter and
/// five frames in a hundred lost, and a worse one, 200 ms (12 ticks) with a tick of jitter
/// and a hundred in a thousand lost, over 330 ticks, eight seeds each. Before 2026-12-22 the
/// first profile parted the peers at tick 300 for seed 1 (`docs/design/rollback.md`, *As
/// built: a rollback asked for is kept*): a late record that came in a frame the barrier
/// refused asked for a rollback that was dropped with the refusal, and the tick was never
/// stepped again. Every run ends on one hash, that of a session alone replaying the log of
/// what the peers stepped, with no desync and no record beyond the window.
#[test]
fn long_runs_over_lossy_links_end_on_one_hash() {
    let long = [
        (
            "120 ms, 5 % lost",
            Profile {
                latency_ticks: 7,
                jitter_ticks: 1,
                loss_per_mille: 50,
                duplicate_per_mille: 0,
            },
        ),
        (
            "200 ms, 10 % lost",
            Profile {
                latency_ticks: 12,
                jitter_ticks: 1,
                loss_per_mille: 100,
                duplicate_per_mille: 0,
            },
        ),
    ];
    let mut parted = Vec::new();
    for (name, profile) in long {
        for seed in 1..=8_u64 {
            let mut p = pair(profile, 2, seed);
            run(&mut p, 330);
            let log = p.a.session().rollback().unwrap().log_since(1);
            let mut expected = reference_of_log(&log, 330);
            let want = hash_of(&mut expected);
            let hash_a = hash_of_peer(&mut p.a);
            let hash_b = hash_of_peer(&mut p.b);
            let desync_a = p.a.state().unwrap()["desync"].clone();
            let desync_b = p.b.state().unwrap()["desync"].clone();
            eprintln!(
                "{name}, seed {seed}: a {hash_a}, b {hash_b}, the log's {want}; desync a \
                 {desync_a}, b {desync_b}; rollbacks a {}, b {}; frames {}",
                counted(&p.a, "rollbacks"),
                counted(&p.b, "rollbacks"),
                p.now
            );
            let one = hash_a == want && hash_b == want;
            if one
                && desync_a.is_null()
                && desync_b.is_null()
                && counted(&p.a, "records_beyond_window") == 0
                && counted(&p.b, "records_beyond_window") == 0
            {
                continue;
            }
            parted.push(format!(
                "{name}, seed {seed}: a {hash_a}, b {hash_b}, the log's {want}; desync a \
                 {desync_a}, b {desync_b}"
            ));
        }
    }
    assert!(
        parted.is_empty(),
        "the peers parted:\n{}",
        parted.join("\n")
    );
}

/// What a frame of two peers makes of a simulation, counted with `gamecraft_sim::sim_copies`
/// and `copied_elements` (never timed): a peer's frame that steps a tick makes two copies of
/// its simulation, the snapshot its `sim.step` command takes and the one the ring keeps of
/// it (`gamecraft-engine`'s `rollback.rs`); a rollback makes one more, for the snapshot it
/// puts back, and two for every tick it steps again. A command steps through `Session::run`,
/// which keeps no copy: a host that runs its requests inside a transaction, as the automation
/// host does, keeps one a request (the engine's `tick_walks.rs` counts that). So a whole run
/// makes, for each peer, exactly `2 x ticks + rollbacks + 2 x ticks stepped again` copies.
/// Not one of them copies anything of what the simulation derives from the world.
#[test]
fn a_frame_makes_the_copies_a_tick_needs_and_none_copies_a_list() {
    for (name, profile) in profiles() {
        for seed in [1_u64, 2] {
            let mut p = pair(profile, 2, seed);
            let (copies, copied) = (sim_copies(), copied_elements());
            run(&mut p, 120);
            let mut expected = 0;
            for peer in [&p.a, &p.b] {
                expected += 2 * peer.tick()
                    + counted(peer, "rollbacks")
                    + 2 * counted(peer, "resimulated_ticks");
            }
            assert_eq!(
                sim_copies() - copies,
                expected,
                "{name}, seed {seed}: copies of a simulation over 120 ticks"
            );
            assert_eq!(
                copied_elements() - copied,
                0,
                "{name}, seed {seed}: elements of what the simulation derives that the copies \
                 copied"
            );
            // Over the link with latency the records come late and the peers roll back; over
            // the other they never do (as the run of one hash above shows).
            let late = profile.latency_ticks > 0;
            assert_eq!(
                counted(&p.a, "rollbacks") > 0,
                late,
                "{name}, seed {seed}: a rolled back"
            );
            assert_eq!(
                counted(&p.b, "rollbacks") > 0,
                late,
                "{name}, seed {seed}: b rolled back"
            );
        }
    }
}

/// One frame at a time, over a link without latency, both peers stepping: the copies of a
/// frame are the ones its ticks need (two a peer that steps: the snapshot the command takes
/// and the ring's), a frame that steps nothing makes none, and they copy no list.
#[test]
fn a_frame_that_steps_a_tick_makes_two_copies_a_peer_and_copies_no_list() {
    let (_, profile) = profiles()
        .into_iter()
        .next()
        .expect("the link without latency");
    let mut p = pair(profile, 2, 1);
    for at in 1..=12 {
        let (a, b) = records(at);
        frame(&mut p, Some(a), b, true, true);
    }
    assert_eq!((p.a.tick(), p.b.tick()), (12, 12));
    assert_eq!(
        (counted(&p.a, "rollbacks"), counted(&p.b, "rollbacks")),
        (0, 0)
    );

    // Without an input: the snapshot the command takes and the one the ring keeps, on each
    // peer that steps.
    let (copies, copied) = (sim_copies(), copied_elements());
    frame(&mut p, None, None, true, true);
    assert_eq!((p.a.tick(), p.b.tick()), (13, 13));
    assert_eq!(
        sim_copies() - copies,
        4,
        "a frame that steps a tick makes two copies of the simulation on each peer"
    );
    assert_eq!(copied_elements() - copied, 0, "a copy copied a list");

    // With an input on `a`: the input is a command like any other and keeps no copy of its
    // own; the two a peer that steps are the same.
    let (copies, copied) = (sim_copies(), copied_elements());
    let (a, _) = records(14);
    frame(&mut p, Some(a), None, true, true);
    assert_eq!((p.a.tick(), p.b.tick()), (14, 14));
    assert_eq!(
        sim_copies() - copies,
        4,
        "a frame with an input makes two copies on each peer that steps, as a frame without"
    );
    assert_eq!(copied_elements() - copied, 0, "a copy copied a list");

    // A frame that steps nothing on `b` (its host waits): no copy there, two on `a`.
    let (copies, copied) = (sim_copies(), copied_elements());
    frame(&mut p, None, None, true, false);
    assert_eq!((p.a.tick(), p.b.tick()), (15, 14));
    assert_eq!(
        sim_copies() - copies,
        2,
        "a frame that steps nothing makes no copy of the simulation"
    );
    assert_eq!(copied_elements() - copied, 0, "a copy copied a list");
    assert_eq!(
        (counted(&p.a, "rollbacks"), counted(&p.b, "rollbacks")),
        (0, 0)
    );
}
