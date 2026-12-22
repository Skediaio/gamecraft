//! A dig over the relay (`docs/design/rollback.md`, *The relay*): three peers over real
//! sockets and a relay that delays, loses and repeats what it forwards. One drives the
//! machine and digs, one watches, and the third joins late, while the bucket is lifting its
//! load: it replays the confirmed ticks from the start, the cut ground with them, and the
//! three end on one hash. The oracles are counted, never timed.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod digger;

use gamecraft_engine::Session;
use gamecraft_engine::rollback::RollbackSettings;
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
        )
        .unwrap();
        End {
            peer,
            session,
            own,
            digs,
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
            // record that did not change is not sent); the others stand and give nothing.
            if ticks == 1
                && self.digs
                && let Some(mut input) = digger::held_at(at)
            {
                input["entity"] = json!(self.own.0);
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
    let mut now = 0;
    let confirmed = |end: &End| {
        end.state()["confirmed_tick"]
            .as_u64()
            .is_some_and(|tick| tick >= end_tick())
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
        let limit = started_at.map_or(2000, |started_at| started_at + end_tick() + 1200);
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
        assert_eq!(end.tick(), end_tick(), "{who}");
        let state = end.state();
        assert_eq!(state["mode"], "relay", "{who}: {state}");
        assert_eq!(state["phase"], "running", "{who}: {state}");
        assert_eq!(state["desync"], Value::Null, "{who}: {state}");
        assert_eq!(state["confirmed_tick"], end_tick(), "{who}: {state}");
        assert_eq!(state["relay"]["bad_frames"], 0, "{who}: {state}");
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
    let caught_up = c.state()["catch_up_ticks"].as_u64().unwrap();
    assert!(
        (LATE_AFTER - 200..=LATE_AFTER + 100).contains(&c.peer.start_tick()),
        "the joiner replayed {} ticks",
        c.peer.start_tick()
    );
    assert!(caught_up >= c.peer.start_tick(), "{caught_up}");
    eprintln!(
        "relay dig: cut {cut_a:.3} m³, set down {fill_a:.3} m³, hash {hash_a}; the joiner \\
         replayed {} ticks from the start and caught up {caught_up}; the log holds {} \\
         records",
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
