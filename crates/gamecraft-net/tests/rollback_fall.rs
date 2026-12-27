//! A fall over the peer mode (`docs/design/rollback.md`, `docs/design/death.md`, *In a
//! shared game*): every peer simulates the fall, in the tick the hit that caused it was
//! stepped on that peer. A peer that steps a tick on a prediction of another's record (nothing
//! written, so: the shot not yet fired) steps it again when the real record comes, and the
//! fall begins in the tick of the record, not in the tick the peer first heard of it. The
//! peers end on one hash, and a peer that joins late replays the confirmed log to the same
//! hash, the fall included.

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
use gamecraft_sim::collapse::FallStage;
use gamecraft_world::{Character, Component, EntityDraft, EntityId, Health, Launcher, World};
use serde_json::{Value, json};

/// The input delay every run uses, ticks: the frame that steps a tick is this far behind the
/// frame that made its records, so a peer steps some ticks on predictions.
const DELAY: u8 = 2;
/// The frame the scout fires on: well after the start, so the shot's record is stepped on
/// ticks the other peer had predicted.
const FIRE_AT: u64 = 40;
/// The ticks every run steps to: past the fall and its settling.
const TICKS: u64 = 400;

/// The example world with the `Scout`, two metres east the `Walker`, and four metres east the
/// `Late` one, who stands: the seat a late joiner takes. All fall when they go down, have
/// health and carry a launcher.
fn armed() -> World {
    let mut world = gamecraft_engine::example_world();
    let scout = world
        .entities()
        .find(|e| e.character().is_some())
        .expect("the scout")
        .id;
    let mut players = vec![scout];
    for (name, x) in [("Walker", 2.0), ("Late", 4.0)] {
        players.push(
            world
                .add_entity(EntityDraft {
                    name: name.into(),
                    position: [x, 0.0, 0.0],
                    components: vec![Component::Character(Character::falling())],
                    ..EntityDraft::default()
                })
                .unwrap(),
        );
    }
    for id in players {
        let entity = world.entity_mut(id).expect("the entity");
        *entity.character_mut().expect("a character") = Character::falling();
        // The scout of the example world already carries its launcher.
        if !entity
            .components
            .iter()
            .any(|c| matches!(c, Component::Launcher(_)))
        {
            entity
                .components
                .push(Component::Launcher(Launcher::default()));
        }
        if !entity
            .components
            .iter()
            .any(|c| matches!(c, Component::Health(_)))
        {
            entity.components.push(Component::Health(Health::default()));
        }
    }
    world.validate().unwrap();
    world
}

fn playing(world: &World) -> Session {
    let mut session = Session::new(world.clone());
    session.run("sim.start", &Value::Null).unwrap();
    session
}

/// Three seats from the start, the third empty until a late joiner takes it; nobody waits for
/// an empty seat.
fn settings() -> RollbackSettings {
    RollbackSettings {
        peers: 3,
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

/// Two peers over two links: `a` plays the scout, who fires once and stands; `b` the walker,
/// who walks north across the scout's line.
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
    for peer in [&mut a, &mut b] {
        peer.session_mut().rollback_peer_left(2).unwrap();
    }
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

/// The scout's record at frame `at`, aiming from where `session` has the scout at where it has
/// the walker (east of it, walking north): it stands, aims, and fires once. The walker's: it
/// walks north, running.
fn records(session: &Session, scout: EntityId, walker: EntityId, at: u64) -> (Value, Value) {
    let (me, him) = (
        session.live().and_then(|sim| sim.character_state(scout)),
        session.live().and_then(|sim| sim.character_state(walker)),
    );
    let (yaw, pitch) = match (me, him) {
        (Some(me), Some(him)) => {
            let (dx, dz) = (
                him.position[0] - me.position[0],
                him.position[2] - me.position[2],
            );
            let dy = him.position[1] + 1.2 - (me.position[1] + 1.6);
            (
                gamecraft_math::yaw_of(dx, dz).unwrap_or(0.0),
                dy.atan2(dx.hypot(dz)).to_degrees(),
            )
        }
        _ => (270.0, 0.0),
    };
    (
        json!({
            "forward": 0.0,
            "yaw_deg": yaw,
            "pitch_deg": pitch,
            "fire": at == FIRE_AT,
        }),
        json!({"forward": 1.0, "run": true, "yaw_deg": 0.0}),
    )
}

/// One frame of both peers.
fn frame(p: &mut Pair, step_a: bool, step_b: bool) {
    let (a, b) = records(p.a.session(), p.scout, p.walker, p.now + 1);
    if step_a {
        let mut input = a;
        input["entity"] = json!(p.scout.0);
        if let Err(e) = p.a.session_mut().run("sim.input", &input) {
            assert!(
                e.to_string()
                    .contains("behind the present of the others and catches up first"),
                "a: {e}"
            );
        }
    }
    if step_b {
        let mut input = b;
        input["entity"] = json!(p.walker.0);
        if let Err(e) = p.b.session_mut().run("sim.input", &input) {
            assert!(
                e.to_string()
                    .contains("behind the present of the others and catches up first"),
                "b: {e}"
            );
        }
    }
    p.now += 1;
    let waiting = |e: &gamecraft_engine::CommandError| e.to_string().contains("waits for");
    if step_a {
        if let Err(e) = p.a.frame(p.now) {
            assert!(waiting(&e), "a: {e}");
        }
    } else {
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

fn settle(p: &mut Pair, ticks: u64) {
    let confirmed = |peer: &Peer| counted(peer, "confirmed_tick");
    while confirmed(&p.a) < ticks || confirmed(&p.b) < ticks {
        frame(p, false, false);
        assert!(p.now < ticks * 8, "the last ticks are not confirmed");
    }
}

/// What a peer's simulation says of the walker's fall: its stage and the tick it began, and
/// the walker's health; `None` while it stands.
fn fall_of(peer: &Peer, walker: EntityId) -> Option<(FallStage, u64)> {
    peer.session()
        .live()
        .and_then(|sim| sim.fallen(walker))
        .map(|fallen| (fallen.stage, fallen.since_tick))
}

fn health_of(peer: &Peer, walker: EntityId) -> f64 {
    peer.session()
        .live()
        .and_then(|sim| sim.world().entity(walker))
        .and_then(|e| e.health())
        .map(|h| h.current)
        .unwrap_or(f64::NAN)
}

/// A session alone that steps the records a peer's log holds, at the tick it stepped them.
fn reference_of_log(
    world: &World,
    log: &[gamecraft_engine::rollback::TickInputs],
    ticks: u64,
) -> Session {
    let mut s = playing(world);
    for tick in 1..=ticks {
        for changes in log.iter().filter(|changes| changes.tick == tick) {
            for record in &changes.records {
                let all = serde_json::to_value(&record.input).unwrap();
                let mut input = serde_json::Map::new();
                for field in [
                    "forward",
                    "right",
                    "run",
                    "jump",
                    "yaw_deg",
                    "pitch_deg",
                    "fire",
                ] {
                    if let Some(value) = all.get(field) {
                        input.insert(field.into(), value.clone());
                    }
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
    ]
}

#[test]
fn a_hit_stepped_on_a_prediction_and_taken_back_takes_the_fall_with_it() {
    let world = armed();
    // Alone, the shot brings the walker down: the oracle for the tick it begins.
    let scout = world
        .entities()
        .find(|e| e.character().is_some())
        .expect("the scout")
        .id;
    let walker = named(&world, "Walker");
    let mut alone = playing(&world);
    for at in 1..=TICKS {
        let (a, b) = records(&alone, scout, walker, at);
        let mut a = a;
        a["entity"] = json!(scout.0);
        let mut b = b;
        b["entity"] = json!(walker.0);
        alone.run("sim.input", &a).unwrap();
        alone.run("sim.input", &b).unwrap();
        alone.run("sim.step", &json!({"ticks": 1})).unwrap();
    }
    let oracle = fall_of_peer_session(&alone, named(&world, "Walker"));
    let (oracle_stage, oracle_since) = oracle.expect("the walker falls in a session alone");
    assert_eq!(oracle_stage, FallStage::Resting, "at rest by {TICKS}");
    for (name, profile) in profiles() {
        for seed in [1_u64, 2] {
            let label = format!("{name}, seed {seed}");
            let mut p = pair(&world, profile, seed);
            // The walker stands on b until the scout's record of the shot reaches it, then
            // falls from the tick that record is of; both peers end on one hash, the hash of
            // a session alone stepping either's log.
            let mut predicted_standing = 0;
            let mut fallen_at = None;
            while p.a.tick() < TICKS || p.b.tick() < TICKS {
                let before = fall_of(&p.b, p.walker).map(|(stage, _)| stage);
                let (step_a, step_b) = (p.a.tick() < TICKS, p.b.tick() < TICKS);
                frame(&mut p, step_a, step_b);
                let after = fall_of(&p.b, p.walker);
                if p.b.tick() >= FIRE_AT + u64::from(DELAY) && before.is_none() && after.is_none() {
                    predicted_standing += 1;
                }
                if let Some((_, since)) = after
                    && fallen_at.is_none()
                {
                    fallen_at = Some((p.b.tick(), since));
                }
            }
            settle(&mut p, TICKS);
            let (b_tick, b_since) = fallen_at.unwrap_or_else(|| panic!("{label}: never fell"));
            println!(
                "{label}: b stepped {predicted_standing} ticks past the shot with the walker \
                 standing, then the fall began at tick {b_since} (b was at {b_tick}); alone \
                 {oracle_since}"
            );
            assert!(
                b_since <= oracle_since + u64::from(DELAY) + 1,
                "{label}: the fall began near the shot's tick, not when b first heard of it"
            );
            let (ha, hb) = (hash_of(p.a.session_mut()), hash_of(p.b.session_mut()));
            assert_eq!(ha, hb, "{label}: one hash");
            let reference = hash_of(&mut reference_of_log(
                &world,
                &p.a.session().rollback().unwrap().log_since(0),
                TICKS,
            ));
            assert_eq!(
                ha, reference,
                "{label}: the hash of a session alone on a's log"
            );
            assert_eq!(
                health_of(&p.a, p.walker),
                health_of(&p.b, p.walker),
                "{label}"
            );
            assert_eq!(
                fall_of(&p.a, p.walker),
                fall_of(&p.b, p.walker),
                "{label}: the same record of the fall"
            );
            // A late joiner replays the confirmed log to the same hash, the fall included.
            let head =
                p.a.session()
                    .rollback()
                    .unwrap()
                    .confirmed()
                    .expect("a confirmed tick");
            let late_one = named(&world, "Late");
            let mut late = playing(&world);
            late.join_rollback(settings(), 2, Some(vec![late_one]))
                .unwrap();
            late.rollback_peer_joined(0, Some(vec![p.scout])).unwrap();
            late.rollback_peer_joined(1, Some(vec![p.walker])).unwrap();
            late.rollback_catch_up(p.a.session().rollback().unwrap().log_since(0), head)
                .expect("the replay ends on the hash it was told");
            let late_fall = fall_of_peer_session(&late, p.walker);
            assert_eq!(
                late_fall,
                fall_of(&p.a, p.walker),
                "{label}: the late joiner's fall is the others'"
            );
            assert_eq!(
                late.live().unwrap().state_hash(),
                head.hash,
                "{label}: the head's hash"
            );
        }
    }
}

fn named(world: &World, name: &str) -> EntityId {
    world
        .entities()
        .find(|e| e.name == name)
        .unwrap_or_else(|| panic!("no {name}"))
        .id
}

fn fall_of_peer_session(session: &Session, walker: EntityId) -> Option<(FallStage, u64)> {
    session
        .live()
        .and_then(|sim| sim.fallen(walker))
        .map(|fallen| (fallen.stage, fallen.since_tick))
}
