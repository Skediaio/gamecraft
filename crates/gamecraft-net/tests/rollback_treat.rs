//! A treatment over the peer mode (`docs/design/rollback.md`, *Limits and open*;
//! `docs/design/ballistics.md`, *Treatment by one key*): the input's `treat` and the host's
//! `body.treat` are refused in a session of peers, and a key treats all the same. The pack
//! binds a key to an action, the action travels with the record, and a trigger on it runs
//! `body.treat` with `by: "$who"` inside the tick: every peer runs the tick alike, the
//! simulation chooses the zone and the item on each from the same state, and the peers end on
//! the hash of one session given the same records. A trigger on the `bleeding` itself treats
//! too. Over a link with latency the press comes late at the other peer, which steps the start
//! of the treatment again after a rollback, and ends on the same hash.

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
use gamecraft_world::{
    Character, Component, Container, EntityDraft, EntityId, Health, HitZone, HitZones, Item,
    Launcher, Slot, Step, TreatSite, Treatment, TreatmentKind, Trigger, When, World,
};
use serde_json::{Value, json};

/// The input delay every run uses, ticks.
const DELAY: u8 = 2;

/// The frame the medic fires, and the one before the wound is there.
const SHOT: u64 = 30;
/// The frame the player presses the key, and the one it lets go.
const PRESS: u64 = 90;
/// The ticks every run steps to: the dressing (4 s) is long done.
const END: u64 = 500;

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

/// A big flat world (1024 m) without wind.
fn range() -> World {
    let mut w = World::new("range", 11);
    w.terrain = Some(gamecraft_world::Terrain {
        size_m: 1024.0,
        cell_m: 4.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..gamecraft_world::Terrain::default()
    });
    w.environment.wind_speed_mps = 0.0;
    w
}

/// A health of `max` and `current`, 5000 mL of blood, down at 0.35 of it.
fn blood(max: f64, current: f64) -> Health {
    Health {
        max,
        current,
        armor: 0.0,
        blood_volume_ml: Some(5000.0),
        bleed_down_share: Some(0.35),
        incapacitation: None,
    }
}

/// A harmless round that goes 0.2 m through tissue without spread: the wound opens and the
/// health stays.
fn harmless() -> Launcher {
    Launcher {
        muzzle_velocity_mps: 922.0,
        mass_kg: 0.00402,
        ballistic_coefficient: 135.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 30,
        reload_s: 2.5,
        damage_per_joule: 0.0,
        muzzle_height_m: 1.5,
        max_flight_s: 10.0,
        sound_range_m: 0.0,
        diameter_mm: Some(5.7),
        penetrator: 0.6,
        tissue_depth_m: Some(0.2),
        ..Launcher::default()
    }
}

/// Where they stand: the patient at [0, 0, -10] facing north, its left thigh at x = -0.105
/// (0.35 of a radius of 0.3 m) and 0.4 m up; the shooter a metre and a half west of it, which
/// fires east into the thigh; the medic a metre and a half east of it, within its reach.
const PATIENT_AT: [f64; 3] = [0.0, 0.0, -10.0];
const SHOOTER_AT: [f64; 3] = [-1.5, 0.0, -10.0];
const MEDIC_AT: [f64; 3] = [1.5, 0.0, -10.0];
const THIGH: [f64; 3] = [-0.105, 0.4, -10.0];

/// The range with a patient whose left thigh bleeds 200 mL/min (heavy: alone it downs the
/// body in nine minutes), a shooter with a harmless launcher and a medic with a dressing in
/// its kit, and
/// `trigger` of the world: the trigger that treats.
fn world(trigger: Trigger) -> (World, EntityId, EntityId, EntityId) {
    let mut w = range();
    let mut thigh = HitZone::defaults()
        .into_iter()
        .find(|z| z.name == "leg_left")
        .unwrap();
    thigh.bleed_ml_per_min = Some(200.0);
    let patient = w
        .add_entity(EntityDraft {
            name: "Patient".to_owned(),
            position: PATIENT_AT,
            components: vec![
                Component::Character(Character::default()),
                Component::Health(blood(1000.0, 1000.0)),
                Component::HitZones(HitZones { zones: vec![thigh] }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let dressing = w
        .add_entity(EntityDraft {
            name: "Dressing".to_owned(),
            position: [20.0, 0.0, 20.0],
            components: vec![
                Component::Item(Item::default()),
                Component::Treatment(Treatment {
                    kind: TreatmentKind::Dressing,
                    applies_to: Some(vec![
                        TreatSite::Limb,
                        TreatSite::Junctional,
                        TreatSite::Truncal,
                    ]),
                    duration_s: 4.0,
                    stop_share: Some(0.9),
                    function_share: None,
                    health_per_s: None,
                    blood_ml_per_s: None,
                    up_to: None,
                    revive_health: None,
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let medic = w
        .add_entity(EntityDraft {
            name: "Medic".to_owned(),
            position: MEDIC_AT,
            components: vec![
                Component::Character(Character::default()),
                Component::Health(blood(1000.0, 1000.0)),
                Component::Launcher(harmless()),
                Component::Container(Container {
                    slots: vec![Slot::named("kit")],
                    ..Container::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    w.stow(dressing, medic, "kit").unwrap();
    // The shooter: a character with the harmless launcher, a metre and a half west of the
    // patient, which fires east into its thigh. A treatment needs a treater that stands still
    // with its hands free, and the round lands in the tick it was fired in, so the one who
    // fired is another character than the medic.
    let shooter = w
        .add_entity(EntityDraft {
            name: "Shooter".to_owned(),
            position: SHOOTER_AT,
            components: vec![
                Component::Character(Character::default()),
                Component::Health(blood(1000.0, 1000.0)),
                Component::Launcher(harmless()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    w.triggers.push(trigger);
    (w, patient, medic, shooter)
}

/// The trigger of a key: the action `treat` turned on makes the one who pressed treat the
/// patient, with the zone and the item left to the simulation.
fn key_trigger(patient: EntityId) -> Trigger {
    Trigger {
        id: "treat-key".to_owned(),
        when: When::Action {
            name: "treat".to_owned(),
            on: Some(true),
            who: None,
        },
        condition: None,
        actions: vec![Step {
            command: "body.treat".to_owned(),
            params: json!({"by": "$who", "target": patient.0}),
        }],
        once: false,
        enabled: true,
    }
}

/// The trigger of a bleeding: a wound of the right thigh makes the medic treat it at once.
fn bleeding_trigger(medic: EntityId) -> Trigger {
    Trigger {
        id: "treat-bleeding".to_owned(),
        when: When::Bleeding {
            who: None,
            target: None,
            zone: Some("leg_left".to_owned()),
        },
        condition: None,
        actions: vec![Step {
            command: "body.treat".to_owned(),
            params: json!({"by": medic.0, "target": "$target"}),
        }],
        once: false,
        enabled: true,
    }
}

/// The yaw and the pitch the shooter fires with, from `query.aim` on the document: the
/// solution of its launcher from its eyes to the patient's right thigh.
fn aim(world: &World, shooter: EntityId) -> (f64, f64) {
    let mut s = Session::new(world.clone());
    // The solution on the document, before the peers open their session at tick 0.
    let r = s
        .run("query.aim", &json!({"from": shooter.0, "to": THIGH}))
        .unwrap();
    assert_eq!(r["reachable"], json!(true), "{r}");
    (
        r["yaw_deg"].as_f64().unwrap(),
        r["pitch_deg"].as_f64().unwrap(),
    )
}

/// The records the medic's peer gives, by the frame it gives them in (`None` for the frame of
/// a bleeding run, which presses no key): the shot at [`SHOT`], and the press at [`PRESS`].
fn script(medic: EntityId, shooter: EntityId, aim: (f64, f64), press: bool) -> Vec<(u64, Value)> {
    let mut script = vec![
        (
            SHOT,
            json!({"entity": shooter.0, "yaw_deg": aim.0, "pitch_deg": aim.1, "fire": true}),
        ),
        (
            SHOT + 1,
            json!({"entity": shooter.0, "yaw_deg": aim.0, "pitch_deg": aim.1, "fire": false}),
        ),
    ];
    if press {
        script.push((
            PRESS,
            json!({"entity": medic.0, "actions": {"treat": true}}),
        ));
        script.push((PRESS + 2, json!({"entity": medic.0, "actions": {}})));
    }
    script
}

/// Two peers over two links: `a` plays the medic, `b` the patient.
struct Pair {
    a: Peer,
    b: Peer,
    now: u64,
}

fn pair(
    world: &World,
    profile: Profile,
    seed: u64,
    medic: EntityId,
    shooter: EntityId,
    patient: EntityId,
) -> Pair {
    assert_eq!(world.find("Patient").unwrap(), patient);
    assert_eq!(world.find("Medic").unwrap(), medic);
    assert_eq!(world.find("Shooter").unwrap(), shooter);
    let playing = |seat: usize, own: Vec<EntityId>| {
        let mut session = Session::new(world.clone());
        session.run("sim.start", &Value::Null).unwrap();
        Peer::new(session, settings(), seat, Some(own)).unwrap()
    };
    // The host's peer plays the medic and the shooter; the other the patient.
    let mut a = playing(0, vec![medic, shooter]);
    let mut b = playing(1, vec![patient]);
    // One loopback each way, as the two one-way halves of a connection.
    let to_b = Shared::new(profile, seed);
    let to_a = Shared::new(profile, seed + 1);
    // Each hears the other's handshake with the characters it plays: the seat-th character
    // in id order is not the one here (the medic's id is below the shooter's).
    a.connect(
        1,
        Box::new(Duplex::new(Box::new(to_b.clone()), Box::new(to_a.clone()))),
        Some(vec![patient]),
    )
    .unwrap();
    b.connect(
        0,
        Box::new(Duplex::new(Box::new(to_a.clone()), Box::new(to_b.clone()))),
        Some(vec![medic, shooter]),
    )
    .unwrap();
    Pair { a, b, now: 0 }
}

/// One frame of both peers: the medic's record (only for a peer that steps), a frame each
/// (`a` first). A step that waits for the other peer is not an error: that peer stands still a
/// frame, as its host would, and catches up later.
fn frame(p: &mut Pair, input_a: Option<Value>, step_a: bool, step_b: bool) {
    let refused = |e: &gamecraft_engine::CommandError| {
        let e = e.to_string();
        e.contains("behind the present of the others and catches up first")
            || e.contains("waits for")
    };
    if let (Some(input), true) = (input_a, step_a)
        && let Err(e) = p.a.session_mut().run("sim.input", &input)
    {
        assert!(refused(&e), "a: {e}");
    }
    p.now += 1;
    if step_a {
        if let Err(e) = p.a.frame(p.now) {
            assert!(refused(&e), "a: {e}");
        }
    } else {
        p.a.read(p.now);
        p.a.session_mut()
            .run("sim.step", &json!({"ticks": 0}))
            .unwrap();
    }
    if step_b {
        if let Err(e) = p.b.frame(p.now) {
            assert!(refused(&e), "b: {e}");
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

/// Reads on until both peers confirmed the tick `ticks`.
fn settle(p: &mut Pair, ticks: u64) {
    let confirmed = |peer: &Peer| counted(peer, "confirmed_tick");
    while confirmed(&p.a) < ticks || confirmed(&p.b) < ticks {
        frame(p, None, false, false);
        assert!(p.now < ticks * 8, "the last ticks are not confirmed");
    }
}

/// Runs both peers to [`END`], the medic's records given at their frames.
fn run(p: &mut Pair, script: &[(u64, Value)]) {
    while p.a.tick() < END || p.b.tick() < END {
        let at = p.a.tick().saturating_add(1);
        let input = script
            .iter()
            .find(|(frame, _)| *frame == at)
            .map(|(_, input)| input.clone());
        frame(p, input, p.a.tick() < END, p.b.tick() < END);
        assert!(p.now < END * 4, "the peers do not catch up");
    }
    settle(p, END);
}

/// A session alone with the same records, each given the `DELAY` frames later, as a session of
/// peers steps it: the tick the record is for is the same.
fn alone(world: &World, script: &[(u64, Value)]) -> Session {
    let mut session = Session::new(world.clone());
    session.run("sim.start", &Value::Null).unwrap();
    for frame in 1..=END {
        if let Some((_, input)) = script
            .iter()
            .find(|(at, _)| *at + u64::from(DELAY) == frame)
        {
            session
                .run("sim.input", input)
                .unwrap_or_else(|e| panic!("sim.input at frame {frame}: {e}"));
        }
        session
            .run("sim.step", &json!({"ticks": 1}))
            .unwrap_or_else(|e| panic!("sim.step at frame {frame}: {e}"));
    }
    session
}

fn hash(session: &mut Session) -> String {
    session
        .run("sim.state", &Value::Null)
        .unwrap()
        .get("hash")
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned()
}

/// What `sim.state` says of the patient (its dressings, and whether a treatment runs), with
/// the trigger errors of the session.
fn patient_state(session: &mut Session, patient: EntityId) -> (Value, Value) {
    let state = session.run("sim.state", &json!({"hash": false})).unwrap();
    let patient = state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == patient.0)
        .cloned()
        .unwrap_or_else(|| panic!("no patient in the state"));
    (patient, state["trigger_errors"].clone())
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

/// The refusals of a session of peers: the host's `body.treat` and the input's `treat` name
/// the way, and change nothing.
#[test]
fn in_a_session_the_host_s_command_and_the_input_s_treat_are_refused_naming_the_way() {
    let (world, patient, medic, _) = world(key_trigger(EntityId(0)));
    let mut s = Session::new(world);
    s.run("sim.start", &Value::Null).unwrap();
    s.open_rollback(RollbackSettings::default(), None).unwrap();
    s.rollback_peer_joined(1, None).unwrap();
    let before = hash(&mut s);
    let e = s
        .run("body.treat", &json!({"by": medic, "target": patient}))
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("body.treat") && e.contains("input records only"),
        "{e}"
    );
    let e = s
        .run(
            "sim.input",
            &json!({"entity": medic, "treat": {"target": patient}}),
        )
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("body.treat") && e.contains("action") && e.contains("every peer"),
        "{e}"
    );
    assert_eq!(hash(&mut s), before);
}

/// A press of a key treats on every peer: the action travels with the record, the trigger runs
/// `body.treat` inside the tick, the simulation chooses the zone and the item on each, and
/// both peers end on the hash of one session given the same records. Over the link with
/// latency the press is late at the watcher, which rolls back over the start of the treatment
/// and steps it again, to the same hash.
#[test]
fn a_key_treats_on_every_peer_through_an_action_and_a_trigger_over_a_rollback() {
    // The trigger names the patient, whose id the world gives: the world is built with a
    // trigger put in its place afterwards.
    let (mut world, patient, medic, shooter) = world(key_trigger(EntityId(0)));
    world.triggers[0] = key_trigger(patient);
    let aim = aim(&world, shooter);
    let script = script(medic, shooter, aim, true);
    let mut alone = alone(&world, &script);
    let alone_hash = hash(&mut alone);
    let (patient_alone, errors) = patient_state(&mut alone, patient);
    assert_eq!(
        patient_alone["dressings"],
        json!(["leg_left"]),
        "{patient_alone}"
    );
    assert_eq!(errors, json!([]), "a session alone");
    for (label, profile) in profiles() {
        for seed in [1_u64, 2, 3] {
            let mut p = pair(&world, profile, seed, medic, shooter, patient);
            run(&mut p, &script);
            let said = format!("{label}, seed {seed}");
            let hash_a = hash(p.a.session_mut());
            let hash_b = hash(p.b.session_mut());
            assert_eq!(hash_a, alone_hash, "{said}: the medic's peer");
            assert_eq!(hash_b, alone_hash, "{said}: the watcher's peer");
            let mut peers = [("a", p.a), ("b", p.b)];
            for (who, peer) in peers.iter_mut() {
                let state = peer.state().unwrap();
                assert!(
                    state.get("desync").is_none_or(Value::is_null),
                    "{said}, {who}: {}",
                    state["desync"]
                );
                let (patient, errors) = patient_state(peer.session_mut(), patient);
                assert_eq!(errors, json!([]), "{said}, {who}");
                assert_eq!(patient["dressings"], json!(["leg_left"]), "{said}, {who}");
                assert!(
                    patient.get("treating").is_none(),
                    "{said}, {who}: {patient}"
                );
            }
            if profile.latency_ticks > 0 {
                // The press came late at the watcher: it stepped the tick of the treatment's
                // start again after a rollback.
                assert!(
                    counted(&peers[1].1, "rollbacks") > 0,
                    "{said}: the watcher never rolled back"
                );
            }
        }
    }
}

/// A trigger on the bleeding treats on every peer: the wound opens in the same tick on both,
/// the trigger runs `body.treat` in it, and the peers end on the hash of one session.
#[test]
fn a_bleeding_trigger_treats_on_every_peer() {
    let (mut world, patient, medic, shooter) = world(bleeding_trigger(EntityId(0)));
    world.triggers[0] = bleeding_trigger(medic);
    let aim = aim(&world, shooter);
    let script = script(medic, shooter, aim, false);
    let mut alone = alone(&world, &script);
    let alone_hash = hash(&mut alone);
    let (patient_alone, errors) = patient_state(&mut alone, patient);
    assert_eq!(errors, json!([]), "a session alone");
    assert_eq!(
        patient_alone["dressings"],
        json!(["leg_left"]),
        "{patient_alone}"
    );
    for (label, profile) in profiles() {
        for seed in [1_u64, 2] {
            let mut p = pair(&world, profile, seed, medic, shooter, patient);
            run(&mut p, &script);
            let said = format!("{label}, seed {seed}");
            assert_eq!(
                hash(p.a.session_mut()),
                alone_hash,
                "{said}: the medic's peer"
            );
            assert_eq!(
                hash(p.b.session_mut()),
                alone_hash,
                "{said}: the watcher's peer"
            );
            let mut peers = [("a", p.a), ("b", p.b)];
            for (who, peer) in peers.iter_mut() {
                let (patient, _) = patient_state(peer.session_mut(), patient);
                assert_eq!(patient["dressings"], json!(["leg_left"]), "{said}, {who}");
            }
        }
    }
}
