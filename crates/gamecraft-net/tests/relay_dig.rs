//! A dig over the relay (`docs/design/rollback.md`, *The relay*): three peers over real
//! sockets and a relay that delays, loses and repeats what it forwards. One drives the
//! machine and digs, one watches, and the third joins late, while the bucket is lifting its
//! load: it replays the confirmed ticks from the start, the cut ground with them, and the
//! three end on one hash, that of the last tick as each of them stepped it. The oracles are
//! counted, never timed.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod digger;

use gamecraft_engine::Session;
use gamecraft_engine::rollback::{ROLLBACK_WINDOW_TICKS, RollbackSettings};
use gamecraft_net::rollback::Phase;
use gamecraft_net::{PeerEvent, PeerSession, Profile, Relay};
use gamecraft_world::{EntityId, World};
use serde_json::{Value, json};

/// The frames after the start when the third peer comes: the bucket has curled through the
/// ground and is lifting its load (the curl starts at the tick 483, the lift at 753).
const LATE_AFTER: u64 = 900;

/// The ticks every peer steps to: the frame the script ends on and the heap lies.
fn end_tick() -> u64 {
    digger::START + digger::END_TICKS
}

fn settings() -> RollbackSettings {
    RollbackSettings {
        peers: 3,
        input_delay_ticks: 2,
        ..RollbackSettings::default()
    }
}

/// A peer's end: its connection and its engine session.
struct End {
    peer: PeerSession,
    session: Session,
    own: EntityId,
    /// Whether it plays the driver, who gives the script's actions.
    digs: bool,
    /// Its name, for a failure that says who waits.
    name: String,
    events: Vec<PeerEvent>,
    /// Every refusal of a command, to fail the test on the first.
    errors: Vec<String>,
}

impl End {
    fn connect(relay: &Relay, world: &World, seat: u8, own: &str, digs: bool, seed: u64) -> End {
        let own = world.find(own).unwrap();
        let mut session = digger::playing(world).unwrap();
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
            0,
        )
        .unwrap();
        End {
            peer,
            session,
            own,
            digs,
            name: format!("peer{seat}"),
            events: Vec::new(),
            errors: Vec::new(),
        }
    }

    fn name(&self) -> &str {
        &self.name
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
    /// rollback window, and several ticks without input while the peer is behind the
    /// present (as a late joiner is). Then the packets go out.
    fn frame(&mut self, now: u64) {
        self.events
            .extend(self.peer.before_tick(now, &mut self.session));
        if self.peer.running() {
            let at = self.session.live().map_or(0, |sim| sim.tick());
            let rollback = self.session.rollback();
            let waiting = rollback
                .is_some_and(|rollback| !rollback.waiting_for(at.saturating_add(1)).is_empty());
            let catch_up = rollback.map_or(0, |rollback| rollback.catch_up_ticks());
            let ticks = if waiting || at >= end_tick() {
                0
            } else {
                1 + catch_up
            };
            // The driver gives the actions the script holds at the frame, every frame (a
            // record that did not change is not sent); the others stand and give nothing. It
            // is never far behind: the loop waits for the frames it sent, so a peer is behind
            // by the relay's faults alone, the same on every machine.
            if ticks == 1
                && self.digs
                && let Some(mut input) = digger::held_at(at)
            {
                input["entity"] = json!(self.own.0);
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

#[test]
fn three_peers_dig_at_a_relay_over_sockets_and_end_on_one_hash_with_a_late_joiner() {
    let world = digger::world().unwrap();
    let mut relay = Relay::bind("127.0.0.1:0", 3, &world).unwrap();
    relay.faults(Profile {
        latency_ticks: 2,
        jitter_ticks: 1,
        loss_per_mille: 50,
        duplicate_per_mille: 10,
    });
    // The session starts once both peers said hello; the third peer comes later, while the
    // bucket lifts its load.
    relay.start_wait(u64::MAX);
    let mut a = End::connect(&relay, &world, 0, "Driver", true, 1);
    let mut b = End::connect(&relay, &world, 1, "Watcher", false, 2);
    assert_eq!(a.peer.phase().name(), "connecting");
    let mut said = Vec::new();
    let mut late: Option<End> = None;
    let mut trace = Vec::new();
    let mut started_at: Option<u64> = None;
    // Where a stood when the late joiner was asked for the records it replays: the joiner's
    // start tick is the head of the log a gave then, within the rollback window (a may step on
    // or roll back between the ask and its being caught up).
    let mut asked_at_a: Option<u64> = None;
    let mut now = 0;
    // The session's limit is of the same kind: nothing moved for a while (a peer's tick, its
    // confirmed tick, its phase or a count; a late joiner replays its hundreds of ticks in one
    // read, and under a shared processor that is a minute of work, not of waiting).
    let mut progressed_at = std::time::Instant::now();
    let mut furthest_key = String::new();
    let confirmed = |end: &End| {
        end.state()["confirmed_tick"]
            .as_u64()
            .is_some_and(|tick| tick >= end_tick())
    };
    // Waits until what was sent over the sockets has arrived, by counts: the relay has read
    // every frame the peers wrote, and every peer every frame the relay wrote it (the faults
    // delay, lose and repeat on the relay's clock, which goes on here while no peer steps).
    // A fixed sleep made the peers fall behind by the machine's speed, and bent everything that
    // followed. The limit is of waiting without progress: a count, a tick or a phase that moves
    // starts the clock again (a late joiner replays its hundreds of ticks inside one read), and
    // it may only fail after a pump and a read that came after the last frame was written.
    let mut relay_now = 0;
    let settle = |now: u64, relay_now: &mut u64, relay: &mut Relay, ends: &mut [&mut End]| {
        let mut started = std::time::Instant::now();
        let mut events = Vec::new();
        let seen = |relay: &Relay, ends: &[&mut End]| -> (u64, u64, u64, u64, Vec<(u64, String)>) {
            (
                relay.counters().packets_received,
                relay.counters().packets_sent,
                ends.iter()
                    .map(|end| end.peer.counters().packets_sent)
                    .sum(),
                ends.iter()
                    .map(|end| end.peer.counters().packets_received)
                    .sum(),
                ends.iter()
                    .map(|end| (end.tick(), end.peer.phase().name().to_owned()))
                    .collect(),
            )
        };
        // Counts before anything is pumped: the first round is always a pump after them.
        let mut before = seen(relay, ends);
        loop {
            *relay_now += 1;
            events.extend(relay.pump(*relay_now));
            for end in ends.iter_mut() {
                end.events
                    .extend(end.peer.before_tick(now, &mut end.session));
            }
            let (read_by_relay, sent_by_relay, sent_to_relay, read_by_peers, ticks) =
                seen(relay, ends);
            if read_by_relay == sent_to_relay && read_by_peers == sent_by_relay {
                break events;
            }
            let after = (
                read_by_relay,
                sent_by_relay,
                sent_to_relay,
                read_by_peers,
                ticks,
            );
            if after != before {
                before = after;
                started = std::time::Instant::now();
            } else if started.elapsed() > std::time::Duration::from_secs(10) {
                panic!(
                    "the frames did not arrive in 10 s without progress: the relay read \
                     {read_by_relay} of the {sent_to_relay} the peers wrote, the peers read \
                     {read_by_peers} of the {sent_by_relay} the relay wrote ({}); relay: {}",
                    ends.iter()
                        .map(|end| {
                            format!(
                                "{}: sent {} read {} phase {} tick {}",
                                end.name(),
                                end.peer.counters().packets_sent,
                                end.peer.counters().packets_received,
                                end.peer.phase().name(),
                                end.tick()
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(", "),
                    relay.state_json()
                );
            }
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
    };
    loop {
        now += 1;
        if started_at.is_none()
            && *a.peer.phase() == Phase::Waiting
            && *b.peer.phase() == Phase::Waiting
        {
            relay.start_wait(0);
        }
        relay_now += 1;
        for event in relay.pump(relay_now) {
            said.push(format!("now {now}: {}", event.line()));
            if event
                .line()
                .contains("is asked for the records peer 2 replays")
            {
                asked_at_a = Some(a.tick());
            }
        }
        a.frame(now);
        b.frame(now);
        if let Some(late) = late.as_mut() {
            late.frame(now);
        }
        // Everything sent this tick has arrived before the next steps; what the relay said
        // meanwhile is said here too.
        let mut events = match late.as_mut() {
            Some(late) => settle(now, &mut relay_now, &mut relay, &mut [&mut a, &mut b, late]),
            None => settle(now, &mut relay_now, &mut relay, &mut [&mut a, &mut b]),
        };
        for event in events.drain(..) {
            said.push(format!("now {now}: {}", event.line()));
            if event
                .line()
                .contains("is asked for the records peer 2 replays")
            {
                asked_at_a = Some(a.tick());
            }
        }
        if started_at.is_none() && a.peer.running() {
            started_at = Some(now);
        }
        if let Some(started_at) = started_at
            && now == started_at + LATE_AFTER
        {
            late = Some(End::connect(&relay, &world, 2, "Late", false, 3));
        }
        if now % 200 == 0 {
            let brief = |end: &End| {
                let state = end.state();
                format!(
                    "tick {} phase {} confirmed {} desync {} rollbacks {}",
                    end.tick(),
                    state["phase"],
                    state["confirmed_tick"],
                    state["desync"],
                    state["rollbacks"],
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
        // The end is counted in ticks. What is bounded is waiting without progress: nothing
        // of any peer moved for a minute (a machine shared by many runs steps slowly, but it
        // steps).
        let progress = (
            a.tick(),
            b.tick(),
            late.as_ref().map(|late| late.tick()),
            a.state()["confirmed_tick"].as_u64(),
            b.state()["confirmed_tick"].as_u64(),
            relay.counters(),
        );
        let key = format!("{progress:?}");
        if key != furthest_key {
            furthest_key = key;
            progressed_at = std::time::Instant::now();
        }
        assert!(
            progressed_at.elapsed() < std::time::Duration::from_secs(60),
            "nothing moved for a minute (a at {}, b at {}); a {:?} b {:?}; trace: {trace:#?}",
            a.tick(),
            b.tick(),
            a.errors,
            b.errors
        );
    }
    a.refused_nothing("a");
    b.refused_nothing("b");
    let mut c = late.expect("the late joiner connected");
    c.refused_nothing("c");
    // The hash of the last tick as each peer stepped it, not of the live world: a peer that
    // catches up steps past the last tick on records the others have not confirmed, and its
    // live world is another tick's. A tick the ring no longer holds is a failure, named.
    let hash_at_end = |end: &mut End, who: &str| -> String {
        let hash = end
            .session
            .rollback()
            .and_then(|rollback| rollback.hash_of_tick(end_tick()))
            .unwrap_or_else(|| panic!("{who}: the hash of the last tick is kept"));
        format!("{hash:016x}")
    };
    let hash_a = hash_at_end(&mut a, "a");
    let hash_b = hash_at_end(&mut b, "b");
    let hash_c = hash_at_end(&mut c, "c");
    assert_eq!(
        hash_a, hash_b,
        "a and b ended on another hash; relay said: {said:#?}"
    );
    assert_eq!(
        hash_a, hash_c,
        "the late joiner ended on another hash; relay said: {said:#?}"
    );
    for (who, end) in [("a", &a), ("b", &b), ("c", &c)] {
        assert!(
            end.tick() >= end_tick(),
            "{who}: past the last tick ({})",
            end.tick()
        );
        let state = end.state();
        assert_eq!(state["mode"], "relay", "{who}: {state}");
        assert_eq!(state["phase"], "running", "{who}: {state}");
        assert_eq!(state["desync"], Value::Null, "{who}: {state}");
        // Every hash a peer was told of a confirmed tick was its own: a real desync fails
        // here, though the hashes compared above are of the last tick alone.
        assert_eq!(
            state["hash_checks"], state["hash_matched"],
            "{who}: a confirmed tick hashed otherwise: {state}"
        );
        assert!(
            state["hash_checks"]
                .as_u64()
                .is_some_and(|checks| checks >= end_tick() / 2),
            "{who}: the hashes of the confirmed ticks were compared: {state}"
        );
        // Confirmed at least to the last tick.
        assert!(
            state["confirmed_tick"]
                .as_u64()
                .is_some_and(|tick| tick >= end_tick()),
            "{who}: the last tick confirmed: {state}"
        );
        assert_eq!(state["relay"]["bad_frames"], 0, "{who}: {state}");
        // Nothing came too late for anybody: every hash matched, so no record was lost, and
        // the joiner stepped every tick of the log it was given. A late joiner used to say
        // `beyond_window` in every run, though nothing was lost: a record the others sent
        // again for a tick it had already replayed, below its ring, counted as beyond.
        assert_eq!(
            state["beyond_window"],
            Value::Null,
            "{who}: a record said beyond the window though nothing was lost: {state}"
        );
    }
    // The oracle of what they stepped is the log of one of them, replayed on a session alone.
    let log = a.session.rollback().unwrap().log_since(1);
    assert_eq!(
        digger::hash_of(&mut digger::replay(&log, &world, end_tick())),
        hash_a,
        "a dug otherwise than its records say"
    );
    // The dig happened, the same on the three: the joiner replayed the cut ground from the
    // start, with the ticks it was behind.
    let (cut_a, fill_a) = digger::dug(&mut a.session);
    for (who, end) in [("b", &mut b), ("c", &mut c)] {
        let (cut, fill) = digger::dug(&mut end.session);
        assert_eq!((cut, fill), (cut_a, fill_a), "{who}");
    }
    assert!(cut_a >= digger::BUCKET_CAPACITY_M3, "a dug {cut_a} m³ only");
    assert!(
        fill_a >= digger::BUCKET_CAPACITY_M3,
        "a set down {fill_a} m³ only"
    );
    // The joiner replayed the confirmed ticks from the start to the head of the log a gave it
    // when the relay asked: its start tick is within the rollback window of where a stood then
    // (a steps on, and may roll back, while the joiner replays).
    let caught_up = c.state()["catch_up_ticks"].as_u64().unwrap();
    let asked = asked_at_a.expect("the relay asked for the records");
    let start = c.peer.start_tick();
    assert!(
        start.abs_diff(asked) <= ROLLBACK_WINDOW_TICKS,
        "the joiner replayed to tick {start}: a stood at {asked} when it was asked"
    );
    assert!(start >= digger::START, "from the start: {start}");
    assert!(
        caught_up >= start,
        "then caught up {caught_up} from {start}"
    );
    // What the machine's speed may not touch: the dig, the hash, and that a and b are never
    // behind. The joiner's start tick and the rollbacks differ from run to run, for the relay's
    // clock goes on by turns of the waits, so its faults fall elsewhere each time; they are the
    // faults' and only the faults'.
    let counted = |end: &End, name: &str| -> u64 { end.state()[name].as_u64().unwrap_or(0) };
    let rolls: Vec<u64> = [&a, &b, &c]
        .iter()
        .map(|end| counted(end, "rollbacks"))
        .collect();
    let catches: Vec<u64> = [&a, &b, &c]
        .iter()
        .map(|end| counted(end, "catch_up_ticks"))
        .collect();
    eprintln!(
        "relay dig: cut {cut_a:.3} m³, set down {fill_a:.3} m³, hash {hash_a}; the joiner \
         replayed {} ticks from the start and caught up {caught_up}; catch-up {catches:?}; \
         rollbacks {rolls:?}; the log holds {} records",
        c.peer.start_tick(),
        log.iter()
            .map(|changes| changes.records.len())
            .sum::<usize>()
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
}
