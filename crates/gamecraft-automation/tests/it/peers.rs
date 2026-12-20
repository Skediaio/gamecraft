//! A session of peers over the host commands (`docs/design/rollback.md`): two hosts in one
//! process, each its own `Session` of the same world, and an agent between them that carries
//! the packets of net.send to net.receive, as the transport of a socket would.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use common::*;
use gamecraft_automation::Host;
use serde_json::{Value, json};
use std::collections::VecDeque;

/// The example world with a second character, playing.
fn playing() -> Host {
    let mut h = host();
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Walker", "position": [2, 0, 0], "components": [{"type": "character"}]}),
    );
    ok(&mut h, "sim.start", json!({}));
    h
}

/// A record of the scout's peer (`a`) and of the walker's (`b`) at frame `at`: `a` walks
/// and runs every seventh frame, `b` walks sideways from frame 5, changing its footing every
/// frame (a record that changes is the only one a peer sends), and jumps at frame 10.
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

/// The listing of one command.
fn commands(h: &mut Host, params: Value) -> Vec<Value> {
    let reply = ask(
        h,
        json!({"id": 1, "method": "engine.commands", "params": params}),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    reply["result"]["commands"].as_array().unwrap().clone()
}

/// A packet on its way: due at a frame, to a host, from a seat.
type Wire = VecDeque<(u64, usize, usize, Value)>;

/// Two hosts in one session of peers, and the wire between them.
struct Relay {
    a: Host,
    b: Host,
    wire: Wire,
    frame: u64,
    /// The characters the peers play: the scout's and the walker's ids.
    scout: u64,
    walker: u64,
    /// The frames a packet is on its way.
    delay: u64,
    /// The packets still on the wire at the end of a frame are dropped when this is set
    /// (the frames the test holds a peer's packets back).
    hold_b: Option<std::ops::RangeInclusive<u64>>,
}

impl Relay {
    /// `a` opens the session at seat 0, `b` joins at seat 1, each hears the other joined.
    fn new(delay: u64) -> Relay {
        let mut a = playing();
        let mut b = playing();
        let opened = ok(&mut a, "net.open", json!({"peers": 2}));
        assert_eq!(opened["role"], "peer");
        assert_eq!(opened["seat"], 0);
        let scout = opened["own"][0].as_u64().unwrap();
        let joined = ok(&mut b, "net.join", json!({"seat": 1}));
        assert_eq!(joined["role"], "peer");
        assert_eq!(joined["seat"], 1);
        let walker = joined["own"][0].as_u64().unwrap();
        assert_ne!(scout, walker);
        let heard = ok(&mut a, "net.peer.joined", json!({"seat": 1}));
        assert_eq!(heard, json!({"seat": 1, "entities": [walker]}));
        let heard = ok(&mut b, "net.peer.joined", json!({"seat": 0}));
        assert_eq!(heard, json!({"seat": 0, "entities": [scout]}));
        Relay {
            a,
            b,
            wire: Wire::new(),
            frame: 0,
            scout,
            walker,
            delay,
            hold_b: None,
        }
    }

    fn host(&mut self, which: usize) -> &mut Host {
        match which {
            0 => &mut self.a,
            _ => &mut self.b,
        }
    }

    /// Takes the packets of `host` (of seat `seat`) and puts them on the wire.
    fn carry(&mut self, which: usize, seat: usize, due: u64) {
        let packets = ok(self.host(which), "net.send", json!({}));
        let packets = packets["packets"].as_array().cloned().unwrap();
        assert!(
            packets.iter().all(|p| p["seat"] == json!(1 - seat)),
            "{packets:?}"
        );
        for packet in packets {
            self.wire
                .push_back((due, 1 - which, seat, packet["packet"].clone()));
        }
    }

    /// Hands every host what reached it.
    fn deliver(&mut self) {
        let now = self.frame;
        while self.wire.front().is_some_and(|(due, ..)| *due <= now) {
            if let Some((_, to, from, packet)) = self.wire.pop_front() {
                let queued = ok(
                    self.host(to),
                    "net.receive",
                    json!({"seat": from, "packet": packet}),
                );
                assert_eq!(queued["queued"], true);
            }
        }
    }

    /// One frame: a record each (only for a peer that steps), `a` steps, its packets go on
    /// the wire, `b` steps, its packets too, and what is due is handed over.
    fn frame(&mut self, at: u64, step_a: bool, step_b: bool) {
        let (a, b) = records(at);
        if step_a {
            let mut input = a;
            input["entity"] = json!(self.scout);
            ok(&mut self.a, "sim.input", input);
        }
        if let (Some(input), true) = (b, step_b) {
            let mut input = input;
            input["entity"] = json!(self.walker);
            ok(&mut self.b, "sim.input", input);
        }
        self.frame += 1;
        let due = self.frame + self.delay;
        if step_a {
            ok(&mut self.a, "sim.step", json!({"ticks": 1}));
            self.carry(0, 0, due);
        } else {
            ok(&mut self.a, "sim.step", json!({"ticks": 0}));
            self.carry(0, 0, due);
        }
        if step_b {
            ok(&mut self.b, "sim.step", json!({"ticks": 1}));
            if self.hold_b.as_ref().is_none_or(|hold| !hold.contains(&at)) {
                self.carry(1, 1, due);
            } else {
                ok(&mut self.b, "net.send", json!({}));
            }
        } else {
            ok(&mut self.b, "sim.step", json!({"ticks": 0}));
            self.carry(1, 1, due);
        }
        self.deliver();
    }

    /// Runs the script to `ticks`, then frames without records until both confirmed it.
    fn run(&mut self, ticks: u64) {
        let mut at = 0;
        while self.tick(0) < ticks || self.tick(1) < ticks {
            at += 1;
            let step_a = self.tick(0) < ticks;
            let step_b = self.tick(1) < ticks;
            self.frame(at.min(ticks), step_a, step_b);
            assert!(at < ticks * 4, "the peers do not catch up");
        }
        let confirmed = |h: &mut Host| {
            ok(h, "net.state", json!({}))["confirmed_tick"]
                .as_u64()
                .unwrap()
        };
        let mut frames = 0;
        while confirmed(&mut self.a) < ticks || confirmed(&mut self.b) < ticks {
            self.frame(ticks + 1, false, false);
            frames += 1;
            assert!(frames < 16, "the last ticks are not confirmed");
        }
    }

    fn tick(&self, which: usize) -> u64 {
        let h = match which {
            0 => &self.a,
            _ => &self.b,
        };
        h.session().live().map(|sim| sim.tick()).unwrap_or(u64::MAX)
    }

    fn hash(&mut self, which: usize) -> String {
        ok(self.host(which), "sim.state", json!({}))["hash"]
            .as_str()
            .unwrap()
            .to_owned()
    }
}

/// A session alone that plays both characters with the records the peers stepped with
/// (`log`, the confirmed ticks' records of one of them), to `ticks`. The records are taken
/// as the peers stepped them, not as the hosts sampled them per frame: a peer that waits a
/// frame (by the session's pace, when the other's packets are lost) samples the tick it aims
/// at twice, and what it says last is what every peer steps with.
fn one_session(log: &[gamecraft_engine::rollback::TickInputs], ticks: u64) -> String {
    let mut h = playing();
    for tick in 1..=ticks {
        for changes in log.iter().filter(|changes| changes.tick == tick) {
            for record in &changes.records {
                // The fields the records here are made of, as `sim.input` takes them (the
                // stored record carries every field, most of them at their default).
                let all = serde_json::to_value(&record.input).unwrap();
                let mut input = serde_json::Map::new();
                for field in ["forward", "right", "run", "jump"] {
                    input.insert(field.into(), all[field].clone());
                }
                input.insert("entity".into(), json!(record.entity.0));
                ok(&mut h, "sim.input", Value::Object(input));
            }
        }
        ok(&mut h, "sim.step", json!({"ticks": 1}));
    }
    ok(&mut h, "sim.state", json!({}))["hash"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn two_hosts_play_one_session_of_peers_by_relaying_their_packets() {
    for delay in [0_u64, 3] {
        let mut r = Relay::new(delay);
        let documents = (
            r.a.session().document().to_json().unwrap(),
            r.b.session().document().to_json().unwrap(),
        );
        // The frames peer `b`'s packets are held back: its records come late and `a` steps
        // again from a snapshot.
        if delay > 0 {
            r.hold_b = Some(40..=44);
        }
        r.run(120);
        let log = r.a.session().rollback().unwrap().log_since(1);
        // A record that changes is the only one a peer sends, and the log keeps what each
        // tick stepped with: the last change may lie before the last tick.
        assert!(
            log.last()
                .is_some_and(|changes| changes.tick <= 120 && changes.tick >= 118),
            "{log:?}"
        );
        let want = one_session(&log, 120);
        assert_eq!(r.tick(0), 120, "delay {delay}");
        assert_eq!(r.tick(1), 120, "delay {delay}");
        assert_eq!(r.hash(0), want, "delay {delay}: a");
        assert_eq!(r.hash(1), want, "delay {delay}: b");
        for which in [0, 1] {
            let state = ok(r.host(which), "net.state", json!({}));
            assert_eq!(state["role"], "peer");
            assert_eq!(state["peers"], 2);
            assert_eq!(state["desync"], json!(null), "{state}");
            assert_eq!(state["waiting_for"], json!([]), "{state}");
            assert_eq!(state["confirmed_tick"], 120, "{state}");
            assert_eq!(state["links"][0]["joined"], true, "{state}");
            assert_eq!(state["links"][1]["joined"], true, "{state}");
            let checks = state["hash_checks"].as_u64().unwrap();
            assert!(checks > 100, "{state}");
            assert_eq!(state["hash_matched"].as_u64().unwrap(), checks);
            assert_eq!(state["bad_packets"], 0, "{state}");
            assert!(state["packets_sent"].as_u64().unwrap() > 110, "{state}");
        }
        let a = ok(&mut r.a, "net.profile", json!({}));
        assert_eq!(a["role"], "peer");
        assert_eq!(a["seat"], 0);
        let b = ok(&mut r.b, "net.profile", json!({}));
        assert_eq!(b["seat"], 1);
        if delay == 0 {
            assert_eq!(a["rollbacks"], 0, "{a}");
            assert_eq!(b["rollbacks"], 0, "{b}");
        } else {
            // Three frames of wire against two of delay: most frames of `a` are stepped on a
            // prediction and stepped again, and the held-back records roll `b` back too.
            assert!(a["rollbacks"].as_u64().unwrap() > 80, "{a}");
            assert!(a["resimulated_ticks"].as_u64().unwrap() > 80, "{a}");
            assert!(a["late_inputs"].as_u64().unwrap() > 100, "{a}");
            assert!(b["rollbacks"].as_u64().unwrap() > 0, "{b}");
        }
        // A peer leaves: its character keeps its records, and the other goes on alone.
        assert_eq!(
            ok(&mut r.b, "net.leave", json!({})),
            json!({"left": "peers"})
        );
        let error = err(&mut r.b, "net.state", json!({}));
        assert!(error.contains("no network session"), "{error}");
        let left = ok(&mut r.a, "net.peer.left", json!({"seat": 1}));
        assert_eq!(left, json!({"seat": 1, "left": true}));
        ok(&mut r.a, "sim.step", json!({"ticks": 1}));
        assert_eq!(r.tick(0), 121);
        assert_eq!(
            ok(&mut r.a, "net.state", json!({}))["links"][1]["left"],
            true
        );
        assert_eq!(r.a.session().document().to_json().unwrap(), documents.0);
        assert_eq!(r.b.session().document().to_json().unwrap(), documents.1);
    }
}

#[test]
fn the_peer_commands_say_why_they_cannot_and_name_their_parameters() {
    let mut h = host();
    // Nothing plays: no session opens.
    for (id, params) in [
        ("net.open", json!({})),
        ("net.join", json!({"seat": 1})),
        ("net.peer.joined", json!({"seat": 1})),
        ("net.peer.left", json!({"seat": 1})),
        ("net.send", json!({})),
        ("net.receive", json!({"seat": 1, "packet": {}})),
    ] {
        let error = err(&mut h, id, params);
        assert!(
            error.contains(id) && error.contains("sim.start"),
            "{id}: {error}"
        );
        let listed = commands(&mut h, json!({"id": id}));
        assert_eq!(listed[0]["enabled"], false, "{}", listed[0]);
        assert_eq!(listed[0]["right"], "host", "{}", listed[0]);
    }
    // Playing, in no session: the peer commands say net.open first; net.state and the
    // socket's net.leave still say there is no session.
    let mut h = playing();
    let document = h.session().document().to_json().unwrap();
    for (id, params) in [
        ("net.peer.joined", json!({"seat": 1})),
        ("net.peer.left", json!({"seat": 1})),
        ("net.send", json!({})),
        (
            "net.receive",
            json!({"seat": 1, "packet": {"tick": 0, "ack": 0, "inputs": [], "confirmed": null}}),
        ),
    ] {
        let error = err(&mut h, id, params);
        assert!(
            error.contains(id) && error.contains("net.open"),
            "{id}: {error}"
        );
        let listed = commands(&mut h, json!({"id": id}));
        assert_eq!(listed[0]["enabled"], false, "{}", listed[0]);
    }
    let listed = commands(&mut h, json!({"id": "net.open"}));
    assert_eq!(listed[0]["enabled"], true, "{}", listed[0]);
    let listed = commands(&mut h, json!({"id": "net.join"}));
    assert_eq!(listed[0]["enabled"], true, "{}", listed[0]);

    // Bad parameters name the parameter.
    for (id, params, word) in [
        ("net.open", json!({"peers": 1}), "peers"),
        ("net.open", json!({"peers": 5}), "peers"),
        ("net.open", json!({"peers": "two"}), "peers"),
        (
            "net.open",
            json!({"input_delay_ticks": 9}),
            "input_delay_ticks",
        ),
        (
            "net.open",
            json!({"input_delay_ticks": -1}),
            "input_delay_ticks",
        ),
        ("net.open", json!({"entities": ["Nobody"]}), "entities"),
        ("net.open", json!({"entities": [99]}), "entities"),
        ("net.open", json!({"entities": [true]}), "entities"),
        ("net.open", json!({"entities": "Scout"}), "entities"),
        ("net.join", json!({}), "url"),
        ("net.join", json!({"seat": "one"}), "seat"),
        ("net.peer.joined", json!({}), "seat"),
        ("net.peer.joined", json!({"seat": -1}), "seat"),
        ("net.peer.joined", json!({"seat": 5}), "seat"),
        ("net.peer.left", json!({}), "seat"),
        ("net.receive", json!({"seat": 1}), "packet"),
        (
            "net.receive",
            json!({"seat": 1, "packet": {"tick": 0}}),
            "packet",
        ),
        (
            "net.receive",
            json!({"seat": 1, "packet": {"tick": 0, "ack": 0, "inputs": [], "confirmed": null, "extra": 1}}),
            "packet",
        ),
    ] {
        let error = err(&mut h, id, params);
        assert!(error.contains(id) && error.contains(word), "{id}: {error}");
    }
    // `entities` names the characters this peer plays.
    let opened = ok(&mut h, "net.open", json!({"entities": ["Walker"]}));
    let walker = h.session().document().find("Walker").unwrap().0;
    assert_eq!(opened["own"], json!([walker]));
    assert_eq!(opened["input_delay_ticks"], 2);
    // Already in a session: another opens nowhere.
    for (id, params) in [("net.open", json!({})), ("net.join", json!({"seat": 1}))] {
        let error = err(&mut h, id, params);
        assert!(error.contains("net.leave"), "{id}: {error}");
    }
    let listed = commands(&mut h, json!({"id": "net.open"}));
    assert_eq!(listed[0]["enabled"], false, "{}", listed[0]);
    assert!(
        listed[0]["disabledReason"]
            .as_str()
            .unwrap()
            .contains("net.leave")
    );
    // A seat that plays what another plays is refused.
    let left = ok(&mut h, "net.leave", json!({}));
    assert_eq!(left, json!({"left": "peers"}));
    ok(&mut h, "net.open", json!({}));
    let error = err(
        &mut h,
        "net.peer.joined",
        json!({"seat": 1, "entities": ["Scout"]}),
    );
    assert!(error.contains("would play"), "{error}");
    assert_eq!(h.session().document().to_json().unwrap(), document);
}

#[test]
fn a_packet_that_is_not_one_is_refused_and_a_stale_one_is_counted() {
    let mut h = playing();
    ok(&mut h, "net.open", json!({}));
    ok(&mut h, "net.peer.joined", json!({"seat": 1}));
    // A packet the peer of seat 0 would send... from seat 1, then the same one again: stale.
    let packet = json!({"tick": 0, "ack": 0, "inputs": [], "confirmed": null});
    ok(&mut h, "sim.step", json!({"ticks": 1}));
    let queued = ok(&mut h, "net.receive", json!({"seat": 1, "packet": packet}));
    assert_eq!(queued, json!({"seat": 1, "queued": true}));
    ok(&mut h, "sim.step", json!({"ticks": 0}));
    let state = ok(&mut h, "net.state", json!({}));
    assert_eq!(state["links"][1]["known_tick"], 0, "{state}");
    let queued = ok(&mut h, "net.receive", json!({"seat": 1, "packet": packet}));
    assert_eq!(queued["queued"], true);
    ok(&mut h, "sim.step", json!({"ticks": 0}));
    let state = ok(&mut h, "net.state", json!({}));
    assert_eq!(state["stale_packets"], 1, "{state}");
    assert_eq!(state["bad_packets"], 0, "{state}");
    // A packet of the wrong shape never gets in.
    let error = err(
        &mut h,
        "net.receive",
        json!({"seat": 1, "packet": {"tick": "now"}}),
    );
    assert!(
        error.contains("net.receive") && error.contains("packet"),
        "{error}"
    );
    // net.send empties the outbox: the second call carries nothing new.
    let first = ok(&mut h, "net.send", json!({}));
    assert!(!first["packets"].as_array().unwrap().is_empty(), "{first}");
    let again = ok(&mut h, "net.send", json!({}));
    assert_eq!(again["packets"].as_array().unwrap().len(), 0, "{again}");
}
