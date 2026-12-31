//! `sound.emit` (`docs/design/sound.md`, *The echo of a sound*): a sound a command starts at
//! a thing that is no weapon, heard by every ear it reaches (the thing's own included), its
//! echoes off the surfaces around it heard by the length of their way and shown for a while,
//! all of it as data an agent reads; what it refuses; a trigger starting it on an action; and
//! the journal carrying it.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{example, refuse};
use gamecraft_engine::Session;
use gamecraft_math::{Portable, yaw_of};
use gamecraft_world::World;
use serde_json::{Value, json};

/// Where the bell rings: 1.2 m over the ringer's feet.
const RUNG_AT: [f64; 3] = [0.0, 1.2, 0.0];
/// The inner faces of the four walls.
const WALL_M: f64 = 6.0;
/// What a reflection takes off, as the simulation states it.
const ECHO_LOSS_DB: f64 = 6.0;
/// What the air takes per kilometre, the settings' default.
const AIR_DB_PER_KM: f64 = 10.0;
/// The eye of a standing character.
const EYE_M: f64 = 1.65;

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn hash(s: &mut Session) -> String {
    run(s, "sim.state", json!({}))["hash"]
        .as_str()
        .unwrap()
        .to_string()
}

/// The id of the entity named `name` of the world of `s` (the running one while it plays).
fn named(s: &Session, name: &str) -> Value {
    let world = s.current_world();
    let id = world
        .entities()
        .find(|e| e.name == name)
        .unwrap_or_else(|| panic!("no entity named {name}"))
        .id
        .0;
    json!(id)
}

/// The `point` of a `heard` event or of an echo, as three numbers.
fn point_of(v: &Value) -> [f64; 3] {
    [
        v["point"][0].as_f64().unwrap(),
        v["point"][1].as_f64().unwrap(),
        v["point"][2].as_f64().unwrap(),
    ]
}

/// The straight distance between two points, metres.
fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]) * (a[0] - b[0]) + (a[1] - b[1]) * (a[1] - b[1]) + (a[2] - b[2]) * (a[2] - b[2]))
        .sqrt()
}

/// A closed room of 12 m by 12 m on flat ground: four walls of 4 m whose inner faces are
/// `WALL_M` from the centre (a box shape's `size` is its extent; it stands on its entity's
/// position), a bell ringer at the centre and a guest 3 m east and 3 m south of it; with
/// sound settings, playing, one tick in.
fn room() -> Session {
    let mut s = Session::new(World::new("room", 5));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 4}),
    );
    run(&mut s, "sound.set", json!({}));
    for (name, position, size) in [
        (
            "Wall north",
            [0.0, 0.0, -(WALL_M + 0.2)],
            json!([12.8, 4.0, 0.4]),
        ),
        (
            "Wall south",
            [0.0, 0.0, WALL_M + 0.2],
            json!([12.8, 4.0, 0.4]),
        ),
        (
            "Wall east",
            [WALL_M + 0.2, 0.0, 0.0],
            json!([0.4, 4.0, 12.8]),
        ),
        (
            "Wall west",
            [-(WALL_M + 0.2), 0.0, 0.0],
            json!([0.4, 4.0, 12.8]),
        ),
    ] {
        run(
            &mut s,
            "entity.add",
            json!({"name": name, "position": position, "components": [
                {"type": "shape", "kind": "box", "size": size, "solid": true}]}),
        );
    }
    run(
        &mut s,
        "entity.add",
        json!({"name": "Ringer", "at": [0, 0], "components": [{"type": "character"}]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Guest", "at": [3, 3], "components": [{"type": "character"}]}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    s
}

/// The level at the ear of the bell's echo that travels `way` metres in the open, with
/// nothing in between: the bell, less what a reflection takes, the spreading and the air.
fn echo_level(way: f64) -> f64 {
    100.0 - ECHO_LOSS_DB - 20.0 * way.max(1.0).plog10() - AIR_DB_PER_KM * way / 1000.0
}

/// The `heard` events of the next `ticks` ticks' answers, in order.
fn hear(s: &mut Session, ticks: u64) -> Vec<Value> {
    let mut heard = Vec::new();
    for _ in 0..ticks {
        let r = run(s, "sim.step", json!({"ticks": 1}));
        heard.extend(
            r["events"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|e| e["event"] == "heard")
                .cloned(),
        );
    }
    heard
}

/// Rings the bell of the ringer with 64 rays up to 20 m, shown for two seconds.
fn ring(s: &mut Session) -> Value {
    run(
        s,
        "sound.emit",
        json!({"entity": "Ringer", "height_m": 1.2, "level_db": 100, "event": "bell.ring",
               "echo_rays": 64, "echo_max_m": 20, "reveal_s": 2}),
    )
}

#[test]
fn a_rung_bell_is_heard_by_its_ringer_and_its_echoes_come_back_by_their_way() {
    let mut s = room();
    let ringer = named(&s, "Ringer");
    let guest = named(&s, "Guest");
    let walls: Vec<Value> = ["north", "south", "east", "west"]
        .iter()
        .map(|side| named(&s, &format!("Wall {side}")))
        .collect();
    let before = hash(&mut s);
    let r = ring(&mut s);
    assert_eq!(r["tick"], json!(1));
    assert_eq!(r["entity"], ringer);
    assert_eq!(r["point"], json!(RUNG_AT));
    assert_eq!(r["height_m"], json!(1.2));
    assert_eq!(r["level_db"], json!(100.0));
    assert_eq!(r["event"], json!("bell.ring"));
    assert_eq!(r["shown_until_tick"], json!(1 + 120), "two seconds on");
    // The hash does not move: a sound is not state.
    assert_eq!(hash(&mut s), before);

    // Every echo is off the floor or off a wall's inner face, where a straight line from the
    // bell meets it, and its level is the closed form: the bell less what a reflection takes
    // and the way there and back costs.
    let echoes = r["echoes"].as_array().unwrap();
    assert!(
        (20..=64).contains(&echoes.len()),
        "{} echoes: {r}",
        echoes.len()
    );
    let mut off_the_floor = 0;
    for echo in echoes {
        let [x, y, z] = point_of(echo);
        let normal: Vec<f64> = echo["normal"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c.as_f64().unwrap())
            .collect();
        let metres = echo["distance_m"].as_f64().unwrap();
        let straight = distance([x, y, z], RUNG_AT);
        assert!((metres - straight).abs() < 2e-3, "{echo}");
        let on_floor = y.abs() < 1e-6;
        // The ground answers from right under the bell to where a wall is nearer.
        assert!(
            if on_floor {
                (1.2..=8.6).contains(&metres)
            } else {
                (6.0..=20.0).contains(&metres)
            },
            "{echo}"
        );
        if on_floor {
            off_the_floor += 1;
            assert!(x.abs() < WALL_M && z.abs() < WALL_M, "{echo}");
            assert_eq!(echo["entity"], json!(null), "the ground is nobody's");
            assert_eq!(normal, vec![0.0, 1.0, 0.0]);
        } else {
            let side = if (x.abs() - WALL_M).abs() < 1e-6 {
                0
            } else {
                assert!((z.abs() - WALL_M).abs() < 1e-6, "on no wall: {echo}");
                2
            };
            assert!((0.0..=4.0).contains(&y), "{echo}");
            // The normal points out of the wall, back at the bell.
            assert!(normal[side] * [x, y, z][side] < 0.0, "{echo}");
            let name = match (side, [x, y, z][side] > 0.0) {
                (0, true) => "Wall east",
                (0, false) => "Wall west",
                (_, true) => "Wall south",
                (_, false) => "Wall north",
            };
            assert_eq!(echo["entity"], named(&s, name), "{echo}");
            assert!(walls.contains(&echo["entity"]));
        }
        let expected = echo_level(2.0 * metres);
        assert!(
            (echo["level_db"].as_f64().unwrap() - expected).abs() < 0.02,
            "{echo}: {expected}"
        );
        // North is -z and east +x: the yaw of the way from the bell to the surface.
        let direction = echo["direction_deg"].as_f64().unwrap();
        assert!((0.0..360.0).contains(&direction), "{echo}");
        let wanted = yaw_of(x - RUNG_AT[0], z - RUNG_AT[2]).unwrap();
        assert!(
            ((direction - wanted + 180.0).rem_euclid(360.0) - 180.0).abs() < 1e-6,
            "{echo}: {wanted}"
        );
    }
    assert!(
        off_the_floor >= 8,
        "the ground around the bell echoes too: {off_the_floor}"
    );
    let surfaces = echoes.len();

    // The simulation shows each surface until the tick the answer names, fading.
    {
        let sim = s.live().unwrap();
        let shown: Vec<_> = sim.reveals().collect();
        assert_eq!(shown.len(), surfaces);
        assert!(
            shown
                .iter()
                .all(|r| r.until_tick == 121 && r.born_tick == 1)
        );
        assert!((shown[0].share(1) - 1.0).abs() < 1e-9);
        assert!((shown[0].share(61) - 0.5).abs() < 0.01);
    }

    // `sound.audible` lists it as a signal with the pack's event.
    let r = run(&mut s, "sound.audible", json!({"at": [0.0, EYE_M, 0.0]}));
    let sounds = r["sounds"].as_array().unwrap();
    assert_eq!(sounds.len(), 1, "{r}");
    assert_eq!(sounds[0]["kind"], json!("signal"));
    assert_eq!(sounds[0]["event"], json!("bell.ring"));
    assert_eq!(sounds[0]["source"], ringer);
    assert_eq!(sounds[0]["point"], json!(RUNG_AT));
    assert!(
        (sounds[0]["level_db"].as_f64().unwrap() - 100.0).abs() < 0.02,
        "the air takes little of 45 cm: {}",
        sounds[0]["level_db"]
    );
    assert_eq!(sounds[0]["solids"], json!(0));

    // The tick after: both hear the bell (the floor right under it answers in the same tick).
    let heard = hear(&mut s, 1);
    let signals: Vec<&Value> = heard.iter().filter(|e| e["kind"] == "signal").collect();
    assert_eq!(signals.len(), 2, "{heard:?}");
    for e in &signals {
        assert_eq!(e["target"], ringer);
        assert_eq!(e["sound_event"], json!("bell.ring"));
        assert_eq!(e["arrive_tick"], json!(2));
        assert_eq!(e["tick"], json!(2));
        assert_eq!(e["distance_band"], json!(null));
    }
    let own = signals.iter().find(|e| e["who"] == ringer).unwrap();
    assert_eq!(point_of(own), RUNG_AT);
    assert!((own["distance_m"].as_f64().unwrap() - (EYE_M - 1.2)).abs() < 1e-9);
    assert!(
        (own["level_db"].as_f64().unwrap() - 100.0).abs() < 0.02,
        "{}",
        own["level_db"]
    );
    assert_eq!(
        own["direction_deg"],
        json!(null),
        "it is where the listener is"
    );
    let other = signals.iter().find(|e| e["who"] == guest).unwrap();
    let guest_way = distance([3.0, EYE_M, 3.0], RUNG_AT);
    assert!(
        (other["distance_m"].as_f64().unwrap() - guest_way).abs() < 1e-9,
        "{} vs {guest_way}",
        other["distance_m"]
    );
    let expected = 100.0 - 20.0 * guest_way.plog10() - AIR_DB_PER_KM * guest_way / 1000.0;
    assert!((other["level_db"].as_f64().unwrap() - expected).abs() < 1e-9);
    assert!(
        ((other["direction_deg"].as_f64().unwrap() - 45.0 + 180.0).rem_euclid(360.0) - 180.0).abs()
            < 1e-6,
        "the bell is north-west of the guest: {}",
        other["direction_deg"]
    );

    // The echoes come back by the length of their way, each once per listener, with the
    // surface as their point and the ringer as their target: the bell's own way out (one
    // tick) and the way there and back at 343 m/s, rounded up to a tick.
    let first: Vec<Value> = heard
        .iter()
        .filter(|e| e["kind"] == "echo")
        .cloned()
        .collect();
    let rest = hear(&mut s, 8);
    let rest: Vec<Value> = rest.into_iter().filter(|e| e["kind"] == "echo").collect();
    let echoes: Vec<Value> = first.into_iter().chain(rest).collect();
    assert_eq!(
        echoes.len(),
        2 * surfaces,
        "each surface, for each of the two"
    );
    let dt = 1.0 / 60.0;
    for e in &echoes {
        assert_eq!(e["target"], ringer);
        assert_eq!(e["sound_event"], json!("bell.ring"));
        let way = e["distance_m"].as_f64().unwrap();
        let point = point_of(e);
        let floor = point[1].abs() < 1e-6;
        let arrive = e["arrive_tick"].as_u64().unwrap();
        assert_eq!(e["tick"], json!(arrive), "given out when it arrives");
        let ticks = (dt + way / 343.0) / dt;
        let expected_arrive = if (ticks - ticks.round()).abs() < 1e-9 {
            ticks.round()
        } else {
            ticks.ceil()
        };
        assert_eq!(arrive, expected_arrive as u64, "{e}: {ticks}");
        // The way is the surface's distance from the bell and the listener's from the surface.
        let at = if e["who"] == ringer {
            [0.0, EYE_M, 0.0]
        } else {
            assert_eq!(e["who"], guest);
            [3.0, EYE_M, 3.0]
        };
        let back = distance(point, at);
        let there = distance(point, RUNG_AT);
        assert!((way - there - back).abs() < 2e-3, "{e}: {there} + {back}");
        if floor {
            assert!(there >= 1.2, "{e}");
        } else {
            assert!(there >= 6.0, "{e}");
        }
        let expected = echo_level(way);
        assert!(
            (e["level_db"].as_f64().unwrap() - expected).abs() < 0.02,
            "{e}: {expected}"
        );
        assert!((0.0..360.0).contains(&e["direction_deg"].as_f64().unwrap()));
    }

    // Two seconds on the surfaces are shown no more.
    run(&mut s, "sim.step", json!({"ticks": 111}));
    assert_eq!(s.live().unwrap().reveals().count(), 0);
}

#[test]
fn sound_emit_refuses_what_it_cannot_do_naming_the_parameter() {
    let mut s = room();
    refuse(&mut s, "sound.emit", json!({}), &["level_db"]);
    refuse(
        &mut s,
        "sound.emit",
        json!({"level_db": 100}),
        &["`entity`", "`at`"],
    );
    refuse(
        &mut s,
        "sound.emit",
        json!({"entity": "Ringer"}),
        &["level_db"],
    );
    refuse(
        &mut s,
        "sound.emit",
        json!({"entity": "Nobody", "level_db": 100}),
        &["entity"],
    );
    for (params, field) in [
        (json!({"entity": "Ringer", "level_db": 300}), "level_db"),
        (json!({"entity": "Ringer", "level_db": -1}), "level_db"),
        (json!({"entity": "Ringer", "level_db": "loud"}), "level_db"),
        (
            json!({"entity": "Ringer", "level_db": 100, "height_m": -1}),
            "height_m",
        ),
        (
            json!({"entity": "Ringer", "level_db": 100, "height_m": 101}),
            "height_m",
        ),
        (
            json!({"entity": "Ringer", "level_db": 100, "echo_rays": 257}),
            "echo_rays",
        ),
        (
            json!({"entity": "Ringer", "level_db": 100, "echo_rays": -1}),
            "echo_rays",
        ),
        (
            json!({"entity": "Ringer", "level_db": 100, "echo_rays": 2.5}),
            "echo_rays",
        ),
        (
            json!({"entity": "Ringer", "level_db": 100, "echo_rays": 8, "echo_max_m": 0}),
            "echo_max_m",
        ),
        (
            json!({"entity": "Ringer", "level_db": 100, "echo_rays": 8, "echo_max_m": 1001}),
            "echo_max_m",
        ),
        (
            json!({"entity": "Ringer", "level_db": 100, "echo_rays": 8, "reveal_s": -1}),
            "reveal_s",
        ),
        (
            json!({"entity": "Ringer", "level_db": 100, "echo_rays": 8, "reveal_s": 61}),
            "reveal_s",
        ),
        (
            json!({"entity": "Ringer", "level_db": 100, "color": [2, 0, 0]}),
            "color",
        ),
        (
            json!({"entity": "Ringer", "level_db": 100, "color": [0, 0]}),
            "color",
        ),
        (
            json!({"entity": "Ringer", "level_db": 100, "event": ""}),
            "event",
        ),
        (
            json!({"entity": "Ringer", "level_db": 100, "event": 5}),
            "event",
        ),
        (
            json!({"entity": "Ringer", "level_db": 100, "loudness": 3}),
            "loudness",
        ),
        // The kind is a signal or a voice.
        (
            json!({"entity": "Ringer", "level_db": 100, "kind": "shout"}),
            "kind",
        ),
        (
            json!({"entity": "Ringer", "level_db": 100, "kind": 5}),
            "kind",
        ),
        // A voice is somebody's: a wall has none.
        (
            json!({"entity": "Wall north", "level_db": 100, "kind": "voice"}),
            "entity",
        ),
        (
            json!({"entity": "Wall north", "level_db": 100, "kind": "voice"}),
            "not a character",
        ),
    ] {
        refuse(&mut s, "sound.emit", params.clone(), &[field]);
    }
    // A world that is not playing has nothing to hear it.
    let mut idle = room();
    run(&mut idle, "sim.stop", json!({}));
    refuse(
        &mut idle,
        "sound.emit",
        json!({"entity": "Ringer", "level_db": 100}),
        &["sim.start"],
    );
    // A world without sound settings: nothing is heard by level.
    let mut s = example();
    run(&mut s, "sim.start", json!({}));
    refuse(
        &mut s,
        "sound.emit",
        json!({"entity": "Scout", "level_db": 100}),
        &["sound.set"],
    );
    // Without echoes the sound goes out only: nothing is shown.
    run(&mut s, "sound.set", json!({}));
    let r = run(
        &mut s,
        "sound.emit",
        json!({"entity": "Scout", "level_db": 100}),
    );
    assert_eq!(r["echoes"], json!([]));
    assert_eq!(r["event"], json!(null));
    assert_eq!(r["shown_until_tick"], json!(null));
    assert_eq!(r["height_m"], json!(1.0), "a carried thing's default");
    assert_eq!(s.live().unwrap().reveals().count(), 0);
    // Heard and not shown either, with a reveal of no seconds.
    let r = run(
        &mut s,
        "sound.emit",
        json!({"entity": "Scout", "level_db": 100, "echo_rays": 16, "reveal_s": 0}),
    );
    assert!(!r["echoes"].as_array().unwrap().is_empty());
    assert_eq!(r["shown_until_tick"], json!(null), "nothing is shown");
    assert_eq!(s.live().unwrap().reveals().count(), 0);
}

#[test]
fn a_trigger_rings_on_an_action_and_the_journal_carries_a_rung_bell() {
    let mut s = example();
    run(&mut s, "sound.set", json!({}));
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 5}));
    run(
        &mut s,
        "trigger.add",
        json!({"id": "ring-on-radio", "once": false,
                "when": {"event": "action", "name": "radio_talk", "on": true},
                "do": [{"command": "sound.emit", "params": {"entity": "$who", "level_db": 95,
                        "event": "radio.click", "echo_rays": 8, "reveal_s": 1}}]}),
    );
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Scout", "actions": {"radio_talk": true}}),
    );
    let scout = named(&s, "Scout");
    // The trigger fires once the tick of the action's turn is over; the sound starts then and
    // is heard in the next tick's events.
    assert_eq!(s.live().unwrap().reveals().count(), 0, "not yet");
    let of_the_turn = hear(&mut s, 1);
    assert!(
        of_the_turn.iter().all(|e| e["kind"] != "signal"),
        "{of_the_turn:?}"
    );
    let heard = hear(&mut s, 1);
    let signals: Vec<&Value> = heard.iter().filter(|e| e["kind"] == "signal").collect();
    assert_eq!(signals.len(), 1, "{heard:?}");
    assert_eq!(signals[0]["who"], scout);
    assert_eq!(signals[0]["target"], scout, "the scout's own");
    assert_eq!(signals[0]["sound_event"], json!("radio.click"));
    let expected = 95.0 - 10.0 * (EYE_M - 1.0) / 1000.0;
    assert!(
        (signals[0]["level_db"].as_f64().unwrap() - expected).abs() < 0.02,
        "{} vs {expected}",
        signals[0]["level_db"]
    );
    assert!(
        s.live().unwrap().reveals().count() > 0,
        "the trigger's sound shows too"
    );
    // The same action held is not a new ring.
    let again = hear(&mut s, 1);
    assert!(!again.iter().any(|e| e["kind"] == "signal"), "{again:?}");
    // A ring of the agent's own is journaled, and the journal replays to the same hash.
    let r = run(
        &mut s,
        "sound.emit",
        json!({"entity": "Scout", "level_db": 100, "echo_rays": 4}),
    );
    assert_eq!(r["event"], json!(null));
    let journal = s.journal().unwrap();
    let rung: Vec<_> = journal
        .entries
        .iter()
        .filter(|e| e.command == "sound.emit")
        .collect();
    assert_eq!(
        rung.len(),
        1,
        "the trigger's is the journal's `sim.input` to thank"
    );
    assert_eq!(rung[0].params["echo_rays"], json!(4));
    run(&mut s, "sim.step", json!({"ticks": 5}));
    let journal = s.journal().unwrap();
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(
        Some(replay.hash.clone()),
        journal.end.clone().map(|e| e.hash)
    );
}

#[test]
fn the_example_of_sound_emit_runs() {
    let mut s = room();
    run(
        &mut s,
        "entity.add",
        json!({"name": "Crate", "at": [2, -2], "components": [
            {"type": "shape", "kind": "box", "size": [1, 1, 1], "solid": true}]}),
    );
    let r = run(
        &mut s,
        "sound.emit",
        json!({"entity": "Crate", "level_db": 100, "echo_rays": 32, "echo_max_m": 20}),
    );
    assert_eq!(r["entity"], named(&s, "Crate"));
    assert!(!r["echoes"].as_array().unwrap().is_empty());
}

#[test]
fn a_sound_at_a_point_is_nobodys_and_keeps_from_the_ai_when_told() {
    let mut s = room();
    let (ringer, guest) = (named(&s, "Ringer"), named(&s, "Guest"));
    run(
        &mut s,
        "entity.set_component",
        json!({"id": "Guest", "component": {"type": "behaviour", "mode": "idle"}}),
    );
    let before = hash(&mut s);
    let r = run(
        &mut s,
        "sound.emit",
        json!({"at": [2.0, 1.5, 0.0], "level_db": 90, "event": "bell.ring"}),
    );
    assert_eq!(r["entity"], json!(null), "{r}");
    assert_eq!(r["point"], json!([2.0, 1.5, 0.0]), "{r}");
    assert_eq!(hash(&mut s), before, "a sound is not state");
    let heard = hear(&mut s, 3);
    let ears: Vec<&Value> = heard.iter().map(|e| &e["who"]).collect();
    assert_eq!(ears.len(), 2, "{heard:?}");
    assert!(
        ears.contains(&&ringer) && ears.contains(&&guest),
        "{heard:?}"
    );
    for e in &heard {
        assert_eq!(e["target"], json!(null), "{e}");
        assert_eq!(e["point"], json!([2.0, 1.5, 0.0]), "{e}");
        assert_eq!(e["sound_event"], json!("bell.ring"), "{e}");
    }
    // Kept from the behaviours: the player hears it and its echo, the guest neither.
    run(
        &mut s,
        "sound.emit",
        json!({"at": [2.0, 0.5, 0.0], "height_m": 1.0, "level_db": 90, "ai_hears": false,
               "echo_rays": 16, "echo_max_m": 10}),
    );
    let heard = hear(&mut s, 6);
    assert!(heard.iter().any(|e| e["kind"] == "echo"), "{heard:?}");
    assert!(heard.iter().any(|e| e["kind"] == "signal"), "{heard:?}");
    assert!(heard.iter().all(|e| e["who"] == ringer), "{heard:?}");
    // One of the two, and a voice is somebody's.
    refuse(
        &mut s,
        "sound.emit",
        json!({"at": [0, 1, 0], "entity": "Ringer", "level_db": 90}),
        &["`entity`", "`at`"],
    );
    refuse(
        &mut s,
        "sound.emit",
        json!({"level_db": 90}),
        &["`entity`", "`at`"],
    );
    refuse(
        &mut s,
        "sound.emit",
        json!({"at": [0, 1, 0], "level_db": 90, "kind": "voice"}),
        &["`at`", "voice"],
    );
    refuse(
        &mut s,
        "sound.emit",
        json!({"at": [0, 1], "level_db": 90}),
        &["`at`"],
    );
    refuse(
        &mut s,
        "sound.emit",
        json!({"at": [0, 1, 0], "level_db": 90, "ai_hears": 3}),
        &["`ai_hears`"],
    );
}
