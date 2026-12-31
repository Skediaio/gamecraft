//! A sound that is somebody's voice (`docs/design/sound.md`, *A voice*): `sound.emit` with
//! `kind: "voice"` starts a sound at a character that every ear hears as any sound, and that a
//! behaviour takes by side. A friend's voice does not move it: no search, no pause, no
//! alertness, no order lost; it is remembered for `ai.inspect`. An enemy's, and a neutral's,
//! it takes as it takes a signal. The `heard` trigger filters on the kind.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_world::{EntityId, World};
use serde_json::{Value, json};

/// Where the crier stands: 30 m north of the patrol's route, behind a wall.
const CRIER_AT: [f64; 2] = [30.0, 10.0];
/// How high over its feet a voice starts by default.
const VOICE_HEIGHT_M: f64 = 1.0;
/// A shouted word at arm's length.
const VOICE_DB: f64 = 85.0;

fn ok(s: &mut Session, c: &str, p: Value) -> Value {
    s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"))
}

fn id_of(s: &Session, name: &str) -> u64 {
    s.current_world()
        .entities()
        .find(|e| e.name == name)
        .unwrap_or_else(|| panic!("no entity named {name}"))
        .id
        .0
}

fn inspect(s: &mut Session, name: &str) -> Value {
    ok(s, "ai.inspect", json!({"entity": name}))
}

/// The `heard` events of the next `ticks` ticks' answers, in order.
fn hear(s: &mut Session, ticks: u64) -> Vec<Value> {
    let mut heard = Vec::new();
    for _ in 0..ticks {
        let r = ok(s, "sim.step", json!({"ticks": 1}));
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

/// A character cries out once.
fn cry(s: &mut Session, who: &str, kind: &str) -> Value {
    ok(
        s,
        "sound.emit",
        json!({"entity": who, "kind": kind, "level_db": VOICE_DB, "event": "hurt.groan"}),
    )
}

fn at(s: &Session, name: &str) -> [f64; 2] {
    let p = s
        .current_world()
        .entity(EntityId(id_of(s, name)))
        .unwrap()
        .position;
    [p[0], p[2]]
}

fn near(a: [f64; 2], b: [f64; 2], within: f64) -> bool {
    let (dx, dz) = (a[0] - b[0], a[1] - b[1]);
    (dx * dx + dz * dz).sqrt() <= within
}

/// A flat field with sound settings, a wall across the middle and a red patrol with the
/// numbers walking south 30 m from where the crier stands, so that it neither sees the crier
/// nor is seen by it. `crier_side` is the crier's side (`None`: none); `friend_of` names a
/// side the crier's stands to as a friend, if any. Playing, five ticks in.
fn field(crier_side: Option<&str>, friend_of: Option<&str>) -> Session {
    let mut s = Session::new(World::new("Voice", 11));
    ok(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    ok(
        &mut s,
        "environment.set",
        json!({"time_of_day_h": 12, "mist": 0, "rain": 0}),
    );
    ok(&mut s, "sound.set", json!({}));
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Wall", "at": [30, -5], "components": [
            {"type": "shape", "kind": "box", "size": [40, 4, 0.4], "solid": true}]}),
    );
    let mut crier = vec![json!({"type": "character"})];
    if let Some(side) = crier_side {
        crier.push(json!({"type": "tags", "tags": [format!("team:{side}").to_string()]}));
    }
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Crier", "at": CRIER_AT, "components": crier}),
    );
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Patrol", "at": [30, -20], "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "behaviour", "mode": "patrol", "team": "red", "route": [[30, -20], [30, -30]],
             "spot_time_s": 1, "wary_s": 10}]}),
    );
    // The crier's side a friend of the patrol's: named once both sides exist.
    if let (Some(side), Some(friend)) = (crier_side, friend_of)
        && side != friend
    {
        ok(
            &mut s,
            "side.relation",
            json!({"a": side, "b": friend, "relation": "friend"}),
        );
    }
    ok(&mut s, "sim.start", json!({}));
    ok(&mut s, "sim.step", json!({"ticks": 5}));
    s
}

/// What each side of the crier makes the patrol do: whether the crier is the patrol's friend.
#[derive(Clone, Copy, PartialEq)]
enum Taken {
    Friend,
    Stranger,
}

#[test]
fn a_patrol_takes_a_voice_by_side_and_remembers_its_own_side_s() {
    let cases: [(Option<&str>, Option<&str>, Taken); 4] = [
        (Some("red"), None, Taken::Friend),
        (Some("green"), Some("red"), Taken::Friend),
        (Some("blue"), None, Taken::Stranger),
        (None, None, Taken::Stranger),
    ];
    for (side, friend_of, taken) in cases {
        let mut s = field(side, friend_of);
        let patrol = id_of(&s, "Patrol");
        let crier = id_of(&s, "Crier");
        let before = inspect(&mut s, "Patrol");
        assert_eq!(before["patrol"]["mode"], "calm", "{side:?}: {before}");
        assert!(before.get("voice").is_none(), "{before}");
        let r = cry(&mut s, "Crier", "voice");
        assert_eq!(r["entity"], crier);
        assert_eq!(
            r["point"],
            json!([CRIER_AT[0], VOICE_HEIGHT_M, CRIER_AT[1]])
        );
        // The ear is the same for every side: the patrol hears the voice as a sound.
        let heard = hear(&mut s, 12);
        let voices: Vec<&Value> = heard
            .iter()
            .filter(|e| e["kind"] == "voice")
            .filter(|e| e["who"] == patrol)
            .collect();
        assert_eq!(voices.len(), 1, "{side:?}: {heard:?}");
        assert_eq!(voices[0]["target"], crier, "{voices:?}");
        assert_eq!(voices[0]["sound_event"], json!("hurt.groan"));
        assert_eq!(
            voices[0]["point"],
            json!([CRIER_AT[0], VOICE_HEIGHT_M, CRIER_AT[1]])
        );
        let heard_tick = voices[0]["tick"].as_u64().unwrap();
        let v = inspect(&mut s, "Patrol");
        let state = v["state"]["state"].as_str().unwrap();
        match taken {
            Taken::Friend => {
                // Nothing of it: no noise, no pause, no wariness, and the route is walked on.
                assert!(v["patrol"]["noise"].is_null(), "{side:?}: {v}");
                assert_eq!(v["patrol"]["pause_left_s"], 0.0, "{side:?}: {v}");
                assert_eq!(v["patrol"]["mode"], "calm", "{side:?}: {v}");
                assert_eq!(v["alertness"], "safe", "{side:?}: {v}");
                assert_eq!(state, "patrol", "{side:?}: {v}");
                // It remembers the voice of its side: who, where and when.
                assert_eq!(v["voice"]["entity"], crier, "{side:?}: {v}");
                assert_eq!(v["voice"]["name"], "Crier", "{side:?}: {v}");
                assert_eq!(v["voice"]["point"], voices[0]["point"], "{side:?}: {v}");
                assert_eq!(v["voice"]["tick"], heard_tick, "{side:?}: {v}");
                // A second cry takes its place: the last one is kept.
                let again = cry(&mut s, "Crier", "voice");
                let _ = again;
                let heard = hear(&mut s, 12);
                let last = heard
                    .iter()
                    .rfind(|e| e["kind"] == "voice" && e["who"] == patrol)
                    .unwrap();
                let v = inspect(&mut s, "Patrol");
                assert_eq!(v["voice"]["tick"], last["tick"], "{v}");
                assert!(v["patrol"]["noise"].is_null(), "{side:?}: {v}");
            }
            Taken::Stranger => {
                // As a signal: a place to look, a pause, wary; and nothing to remember.
                assert_eq!(
                    v["patrol"]["noise"],
                    json!([CRIER_AT[0], VOICE_HEIGHT_M, CRIER_AT[1]]),
                    "{side:?}: {v}"
                );
                assert!(
                    v["patrol"]["pause_left_s"].as_f64().unwrap() > 0.0,
                    "{side:?}: {v}"
                );
                assert_eq!(v["patrol"]["mode"], "wary", "{side:?}: {v}");
                assert_eq!(v["alertness"], "aware", "{side:?}: {v}");
                assert_eq!(state, "patrol", "a wary patrol keeps its route: {v}");
                assert!(v.get("voice").is_none(), "{side:?}: {v}");
            }
        }
    }
}

#[test]
fn a_move_order_keeps_its_route_through_ten_groans_of_a_friend() {
    let mut s = Session::new(World::new("Attack", 12));
    ok(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    ok(
        &mut s,
        "environment.set",
        json!({"time_of_day_h": 12, "mist": 0, "rain": 0}),
    );
    ok(&mut s, "sound.set", json!({}));
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Rifleman", "at": [0, 0], "components": [
            {"type": "character"},
            {"type": "behaviour", "mode": "idle", "team": "red"}]}),
    );
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Hurt", "at": [3, 0], "components": [
            {"type": "character"}, {"type": "tags", "tags": ["team:red"]}]}),
    );
    ok(&mut s, "sim.start", json!({}));
    // The order: move to a point, which is a patrol of one point.
    let r = ok(
        &mut s,
        "gm.order",
        json!({"entity": "Rifleman", "order": "move", "point": [0, -30]}),
    );
    assert_eq!(r["ordered"][0]["route"], json!([[0.0, -30.0]]), "{r}");
    let hurt = id_of(&s, "Hurt");
    ok(&mut s, "sim.step", json!({"ticks": 2}));
    for groan in 1..=10 {
        cry(&mut s, "Hurt", "voice");
        let heard = hear(&mut s, 10);
        assert!(
            heard
                .iter()
                .any(|e| e["kind"] == "voice" && e["target"] == hurt && e.get("who").is_some()),
            "groan {groan} was not heard: {heard:?}"
        );
        let v = inspect(&mut s, "Rifleman");
        assert_eq!(
            v["state"]["state"], "patrol",
            "groan {groan} took the rifleman off its order: {v}"
        );
        assert_eq!(v["voice"]["entity"], hurt, "groan {groan}: {v}");
    }
    // The order is the one it was given, and it walks it to the end.
    let route = s
        .current_world()
        .entity(EntityId(id_of(&s, "Rifleman")))
        .unwrap()
        .behaviour()
        .unwrap()
        .route
        .clone();
    assert_eq!(route, vec![[0.0, -30.0]]);
    // Thirty metres at a walk: about nineteen seconds.
    hear(&mut s, 1200);
    let v = inspect(&mut s, "Rifleman");
    assert_eq!(v["state"]["state"], "patrol", "{v}");
    assert!(
        near(at(&s, "Rifleman"), [0.0, -30.0], 1.5),
        "the rifleman did not arrive: {:?}",
        at(&s, "Rifleman")
    );
    // The same cry as a signal still takes it: the order is lost, it searches the bell.
    ok(
        &mut s,
        "sound.emit",
        json!({"entity": "Hurt", "level_db": VOICE_DB, "event": "bell.ring"}),
    );
    let heard = hear(&mut s, 12);
    assert!(heard.iter().any(|e| e["kind"] == "signal"), "{heard:?}");
    let v = inspect(&mut s, "Rifleman");
    assert_eq!(v["state"]["state"], "search", "{v}");
}

#[test]
fn nobody_searches_towards_its_own_voice_and_a_friend_is_known_by_the_relations_of_the_sides() {
    // A character without a side: its own voice is not a reason to go and look.
    let mut s = Session::new(World::new("Loner", 13));
    ok(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    ok(&mut s, "sound.set", json!({}));
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Loner", "at": [0, 0], "components": [
            {"type": "character"}, {"type": "behaviour", "mode": "idle"}]}),
    );
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Mate", "at": [4, 0], "components": [
            {"type": "character"}, {"type": "tags", "tags": ["team:civ"]}]}),
    );
    ok(&mut s, "sim.start", json!({}));
    cry(&mut s, "Loner", "voice");
    hear(&mut s, 12);
    let v = inspect(&mut s, "Loner");
    assert_eq!(v["state"]["state"], "idle", "{v}");
    assert!(
        v.get("voice").is_none(),
        "its own is not a voice of its side: {v}"
    );
    // Another of no side is a stranger: its voice is a place to look.
    cry(&mut s, "Mate", "voice");
    hear(&mut s, 12);
    let v = inspect(&mut s, "Loner");
    assert_eq!(v["state"]["state"], "search", "{v}");
}

#[test]
fn a_heard_trigger_filters_on_the_kind_and_whose_voice_it_was() {
    let mut s = Session::new(World::new("Help", 14));
    ok(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    ok(&mut s, "sound.set", json!({}));
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Medic", "at": [0, 0], "components": [
            {"type": "character"}, {"type": "behaviour", "mode": "idle", "team": "red"}]}),
    );
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Mate", "at": [4, 0], "components": [
            {"type": "character"}, {"type": "tags", "tags": ["team:red"]}]}),
    );
    // Only a voice of a mate, heard by the medic, is a call for help; a bell is not.
    ok(
        &mut s,
        "trigger.add",
        json!({"id": "help", "once": false,
                "when": {"event": "heard", "kind": "voice", "who": "Medic", "target": "tag:team:red"},
                "do": [{"command": "var.set", "params": {"name": "called", "value": true}}]}),
    );
    ok(
        &mut s,
        "trigger.add",
        json!({"id": "bell", "once": false,
                "when": {"event": "heard", "kind": "signal", "who": "Medic"},
                "do": [{"command": "var.set", "params": {"name": "rung", "value": true}}]}),
    );
    refuse(
        &mut s,
        "trigger.add",
        json!({"id": "shout", "when": {"event": "heard", "kind": "shout"},
                "do": [{"command": "var.set", "params": {"name": "x", "value": true}}]}),
        &["kind"],
    );
    ok(&mut s, "sim.start", json!({}));
    ok(&mut s, "sim.step", json!({"ticks": 1}));
    let vars = |s: &mut Session| ok(s, "scenario.inspect", json!({}))["vars"].clone();
    cry(&mut s, "Mate", "voice");
    hear(&mut s, 12);
    assert_eq!(vars(&mut s)["called"], true, "the mate's voice calls");
    assert!(vars(&mut s).get("rung").is_none(), "no bell rang");
    ok(
        &mut s,
        "sound.emit",
        json!({"entity": "Mate", "level_db": VOICE_DB, "event": "bell.ring"}),
    );
    hear(&mut s, 12);
    assert_eq!(vars(&mut s)["rung"], true, "the mate's bell is a signal");
    // The medic's own bell, heard by itself, is a signal too: the filter is on the kind.
    ok(
        &mut s,
        "sound.emit",
        json!({"entity": "Medic", "level_db": VOICE_DB, "event": "bell.ring"}),
    );
    let heard = hear(&mut s, 12);
    assert!(
        heard
            .iter()
            .any(|e| e["kind"] == "signal" && e.get("who").is_some()),
        "{heard:?}"
    );
}
