//! A dig over the peer mode (`docs/design/rollback.md`): one peer drives the machine from
//! its seat and digs while the other watches, and the ground they end on is one. The state
//! hash covers the tool's load and every sample of the soil layer (`gamecraft-sim`'s
//! `hash_tools`), so two peers on one hash dug the same ground to the bit; a peer that
//! waited by the pace may hold other records than the script's, and the oracle of what they
//! stepped is the log of one of them, replayed on a session alone.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

mod digger;

use std::cell::RefCell;
use std::rc::Rc;

use gamecraft_engine::Session;
use gamecraft_engine::rollback::RollbackSettings;
use gamecraft_net::{Counters, Duplex, Link, Loopback, Peer, Profile};
use gamecraft_world::EntityId;
use serde_json::{Value, json};

/// The input delay every run of these tests uses, ticks.
const DELAY: u8 = 2;

/// The ticks every run steps to: the frame the script ends on and the heap lies.
fn end_tick() -> u64 {
    digger::START + digger::END_TICKS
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

/// Two peers over two links: `a` plays the driver, `b` the watcher.
struct Pair {
    a: Peer,
    b: Peer,
    now: u64,
    driver: EntityId,
}

fn pair(world: &gamecraft_world::World, profile: Profile, seed: u64) -> Pair {
    let machine = digger::machine(&Session::new(world.clone())).unwrap();
    let mut a = Peer::new(
        digger::playing(world).unwrap(),
        settings(),
        0,
        Some(vec![machine.driver]),
    )
    .unwrap();
    let mut b = Peer::new(
        digger::playing(world).unwrap(),
        settings(),
        1,
        Some(vec![machine.watcher]),
    )
    .unwrap();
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
    assert_eq!(a.session().rollback().unwrap().own(), &[machine.driver]);
    assert_eq!(b.session().rollback().unwrap().own(), &[machine.watcher]);
    Pair {
        a,
        b,
        now: 0,
        driver: machine.driver,
    }
}

/// The record the driver's peer holds at the frame `at` of a run nobody waits in (its tick
/// before the frame and one), [`digger::START`] ticks in ([`digger::held_at`]), given every
/// frame (a record that did not change is not sent). Given at the frame `START + x + 1` for the script's frame `x`, it is for
/// the tick `START + x + 1 + DELAY`, the tick a session alone steps it on
/// ([`digger::alone`]); a peer that waits a frame gives it a frame later, and every peer
/// steps what it gave.
fn held(at: u64) -> Option<Value> {
    let mut input = digger::held_at(at.checked_sub(1)?)?;
    input["entity"] = json!(0);
    Some(input)
}

/// One frame of both peers: the driver's record (only for a peer that steps), a frame each
/// (`a` first). A peer that does not step only reads its link. A step that waits for the
/// other peer is not an error of the run: that peer stands still a frame, as its host would,
/// and catches up later.
fn frame(p: &mut Pair, input_a: Option<Value>, step_a: bool, step_b: bool) {
    // A peer that stands more than two behind the present has its input refused and catches
    // up first (it gives the empty record for those ticks, and says so).
    let refused = |e: &gamecraft_engine::CommandError| {
        e.to_string()
            .contains("behind the present of the others and catches up first")
    };
    if let (Some(mut input), true) = (input_a, step_a) {
        input["entity"] = json!(p.driver.0);
        if let Err(e) = p.a.session_mut().run("sim.input", &input) {
            assert!(refused(&e), "a: {e}");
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

/// The actions that are on, by name with their value: of `sim.input`'s `actions` or of a
/// record as the simulation keeps it. One that is 0 is off, as the simulation keeps it, so a
/// script's `{"stick": 0}` is the record that holds none.
fn on(actions: &Value) -> std::collections::BTreeMap<String, f64> {
    actions
        .as_object()
        .map(|actions| {
            actions
                .iter()
                .filter_map(|(name, value)| {
                    value
                        .as_f64()
                        .filter(|value| *value != 0.0)
                        .map(|value| (name.clone(), value))
                })
                .collect()
        })
        .unwrap_or_default()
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
        frame(p, None, false, false);
        assert!(p.now < ticks * 8, "the last ticks are not confirmed");
    }
}

/// Runs the dig on both peers until both stepped its ticks.
fn run(p: &mut Pair) {
    let ticks = end_tick();
    let mut at = 0;
    while p.a.tick() < ticks || p.b.tick() < ticks {
        at += 1;
        // A peer that stepped them all steps no further.
        let step_a = p.a.tick() < ticks;
        let step_b = p.b.tick() < ticks;
        // The script goes by the driver's own tick, as a peer of the command line plays one:
        // a peer that waits a frame gives the record of the tick it still aims at, and the
        // strokes last as many ticks over a link that makes it wait as over one that does not.
        let aimed = held(p.a.tick().saturating_add(1));
        frame(p, aimed, step_a, step_b);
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

/// A seated driver's records are the script's, and the dig is one session's: over a link of
/// no latency the driver's peer keeps one record for each record the script gives, at the
/// tick it is for; the watcher's peer keeps none; neither gives an empty record (nobody
/// waits); and both end on the hash of [`digger::alone`], the script on one session. Until
/// 2026-12-21 the peers kept 169 records for the script's 12 and ended on another hash: a
/// peer kept the record as the host gave it while the simulation stored it tidied (an
/// action of 0 is off), so the record given again was a change every `1 + delay` ticks, and
/// the look the host never gave was seeded from the machine's facing when the record was
/// sampled, two ticks before a session alone takes it.
#[test]
fn a_seated_driver_s_records_are_the_script_s_and_the_dig_is_one_session_s() {
    let profile = Profile {
        latency_ticks: 0,
        jitter_ticks: 0,
        loss_per_mille: 0,
        duplicate_per_mille: 0,
    };
    let ticks = end_tick();
    let world = digger::world().unwrap();
    let alone = digger::hash_of(&mut digger::alone(&world, u64::from(DELAY), ticks).unwrap());
    for seed in [1_u64, 2, 3] {
        let mut p = pair(&world, profile, seed);
        run(&mut p);
        let label = format!("seed {seed}");
        for (who, peer) in [("a", &p.a), ("b", &p.b)] {
            // The script's records, each at the tick it is for, and no other: a peer keeps
            // what its host gave as the simulation stores it, so a record given again is no
            // change.
            let log = peer.session().rollback().unwrap().log_since(1);
            let kept = log
                .iter()
                .flat_map(|changes| {
                    changes
                        .records
                        .iter()
                        .map(move |record| (changes.tick, record))
                })
                .collect::<Vec<_>>();
            let others = kept
                .iter()
                .filter(|(_, record)| record.entity != p.driver)
                .count();
            assert_eq!(
                others, 0,
                "{label}, {who}: records of characters the script does not play"
            );
            let mine = kept
                .iter()
                .filter(|(_, record)| record.entity == p.driver)
                .collect::<Vec<_>>();
            assert_eq!(
                mine.len(),
                digger::script().len(),
                "{label}, {who}: {} records kept for the script's {}",
                mine.len(),
                digger::script().len()
            );
            for ((tick, record), (x, actions)) in mine.iter().zip(digger::script()) {
                assert_eq!(
                    *tick,
                    digger::tick_of(u64::from(DELAY), x),
                    "{label}, {who}"
                );
                assert_eq!(
                    on(&json!(record.input.actions)),
                    on(&actions["actions"]),
                    "{label}, {who}, tick {tick}"
                );
            }
            assert_eq!(counted(peer, "ungiven_ticks"), 0, "{label}, {who}");
        }
        let hash_a = digger::hash_of(p.a.session_mut());
        let hash_b = digger::hash_of(p.b.session_mut());
        assert_eq!(
            hash_a, alone,
            "{label}: a dug otherwise than one session does"
        );
        assert_eq!(
            hash_b, alone,
            "{label}: b dug otherwise than one session does"
        );
        eprintln!("rollback dig, {label}: both end on {hash_a}, one session's {alone}");
    }
}

#[test]
fn two_peers_dig_the_same_ground_and_end_on_one_hash() {
    for (name, profile) in profiles() {
        for seed in [1_u64, 2, 3] {
            let world = digger::world().unwrap();
            let mut p = pair(&world, profile, seed);
            run(&mut p);
            let ticks = end_tick();
            let label = format!("{name}, seed {seed}");
            // The oracle is the log of what they stepped: over a link that loses packets a
            // peer may wait by the pace, and hold a record a frame later than the script.
            let log = p.a.session().rollback().unwrap().log_since(1);
            let want = digger::hash_of(&mut digger::replay(&log, &world, ticks));
            assert_eq!(p.a.tick(), ticks, "{label}");
            assert_eq!(p.b.tick(), ticks, "{label}");
            let hash_a = p.a.session_mut().run("sim.state", &Value::Null).unwrap();
            let hash_a = hash_a["hash"].as_str().unwrap().to_owned();
            let hash_b = p.b.session_mut().run("sim.state", &Value::Null).unwrap();
            let hash_b = hash_b["hash"].as_str().unwrap().to_owned();
            assert_eq!(
                hash_a, want,
                "{label}: a dug otherwise than its records say"
            );
            assert_eq!(hash_b, want, "{label}: b dug otherwise than a");
            for (who, peer) in [("a", &p.a), ("b", &p.b)] {
                let state = peer.state().unwrap();
                assert!(state["desync"].is_null(), "{label}, {who}: {state}");
                assert_eq!(
                    counted(peer, "hash_checks"),
                    counted(peer, "hash_matched"),
                    "{label}, {who}"
                );
                assert!(counted(peer, "hash_checks") > 1000, "{label}, {who}");
                assert_eq!(counted(peer, "bad_packets"), 0, "{label}, {who}");
            }
            // The dig happened, the same on both: a bucket of sand cut and set down again.
            let (cut_a, fill_a) = digger::dug(p.a.session_mut());
            let (cut_b, fill_b) = digger::dug(p.b.session_mut());
            assert!(
                cut_a >= digger::BUCKET_CAPACITY_M3,
                "{label}: a dug {cut_a} m³ only"
            );
            assert!(
                fill_a >= digger::BUCKET_CAPACITY_M3,
                "{label}: a set down {fill_a} m³ only"
            );
            assert_eq!(cut_a, cut_b, "{label}");
            assert_eq!(fill_a, fill_b, "{label}");
            eprintln!(
                "rollback dig {label}: cut {cut_a:.3} m³, set down {fill_a:.3} m³, hash \\
                 {hash_a}; a rolled back {} ticks of {} inputs late, b {} of {}; the log \\
                 holds {} records",
                counted(&p.a, "resimulated_ticks"),
                counted(&p.a, "late_inputs"),
                counted(&p.b, "resimulated_ticks"),
                counted(&p.b, "late_inputs"),
                log.iter()
                    .map(|changes| changes.records.len())
                    .sum::<usize>()
            );
            if profile.latency_ticks == 0 {
                // Nobody waited: the driver's actions reached their ticks as the script gave
                // them, held from each record's tick on. A peer keeps the script's records,
                // one for each the script gives (a record given again is no change).
                let mut actions_at = std::collections::BTreeMap::new();
                for changes in &log {
                    for record in changes
                        .records
                        .iter()
                        .filter(|record| record.entity == p.driver)
                    {
                        actions_at.insert(changes.tick, on(&json!(record.input.actions)));
                    }
                }
                for (x, actions) in digger::script() {
                    let tick = digger::tick_of(u64::from(DELAY), x);
                    assert_eq!(
                        actions_at.get(&tick),
                        Some(&on(&actions["actions"])),
                        "{label}: the actions of the script's frame {x} were not stepped at \
                         tick {tick}"
                    );
                }
                assert_eq!(counted(&p.a, "rollbacks"), 0, "{label}");
                assert_eq!(counted(&p.b, "rollbacks"), 0, "{label}");
            } else {
                // Seven ticks of latency against two of delay: the driver's records are
                // late on the watcher's peer (it steps most frames on a prediction and
                // steps them again, with the ground they moved), and lost packets lose
                // nothing. One rollback for each record of the script, each stepping again
                // at least the link's seven ticks less the jitter's one and the delay's two:
                // twelve rollbacks and forty-eight ticks at least (twelve and 58 with the first
                // seed). Until 2026-12-21 more than sixty were counted: a record the driver's
                // peer gave again each frame, kept as given, differed from the one the
                // simulation stored, and went out as a change every third tick. The watcher
                // gives no record, so the driver's peer never resimulates.
                assert_eq!(counted(&p.a, "rollbacks"), 0, "{label}: a");
                assert_eq!(counted(&p.a, "late_inputs"), 0, "{label}: a");
                assert!(
                    counted(&p.b, "rollbacks")
                        >= u64::try_from(digger::script().len()).unwrap_or(0),
                    "{label}: b: {}",
                    p.b.state().unwrap()
                );
                assert!(counted(&p.b, "resimulated_ticks") >= 48, "{label}: b");
            }
            // The links carried the packets, both ways.
            for (who, peer) in [("a", &p.a), ("b", &p.b)] {
                let other = usize::from(peer.seat() == 0);
                let counters: Vec<&Counters> = peer.counters().iter().collect();
                assert!(counters[other].packets_sent > 100, "{label}, {who}");
                assert!(counters[other].bytes_sent > 1_000, "{label}, {who}");
                assert!(counters[other].packets_received > 100, "{label}, {who}");
            }
        }
    }
}
