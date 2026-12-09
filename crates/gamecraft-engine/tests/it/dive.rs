//! Diving and breath through the commands (`design/water.md`, *Diving and breath*): a
//! swimmer goes under by the crouch input and comes up by the jump; `sim.state` and
//! `entity.get` say its dive only while it keeps a breath, and the state hash counts it only
//! then (a run that never dived is the same hash again once the breath is whole); a trigger
//! waits for `dived` and `surfaced` by who and target, and refuses what is not theirs; out of
//! breath it goes down by drowning through its health; the HUD reads its breath; a bad breath
//! is refused by name. Since 2026-12-09 the same goes for a wader whose head is under water,
//! with the `swim` block or without.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_project::hud::{HudCatalog, HudEntry, Profile};
use gamecraft_sim::{DIVE_BUOYANCY_MPS, DROWNED_FLOAT_DEPTH_M};
use gamecraft_world::{Terrain, TerrainSource, VarValue, World};
use serde_json::{Value, json};
use std::sync::Arc;

/// A session of a flat terrain at height 0, 256 m square, 2 m cells, without entities.
fn flat() -> Session {
    let mut w = World::new("Flat", 1);
    w.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    Session::new(w)
}

/// A pond `level` m deep from x = 2 to x = 12, with `Diver` in it at `at`: a character with
/// its `swim` block on (`breath_s` seconds of breath where `breath_s` is some, tagged
/// `bubble`) and 100 health. Playing.
fn pond_with_diver(level: f64, at: [f64; 3], breath_s: Option<f64>) -> Session {
    let mut s = pond_and_diver(level, at, breath_s);
    s.run("sim.start", &json!({})).unwrap();
    s
}

/// [`pond_with_diver`] before the simulation starts, for what goes into the document.
fn pond_and_diver(level: f64, at: [f64; 3], breath_s: Option<f64>) -> Session {
    let mut s = flat();
    s.run(
        "water.add",
        &json!({"name": "Pond", "level_m": level, "outline": [[2, -20], [12, -20], [12, 20], [2, 20]]}),
    )
    .unwrap();
    let mut swim = json!({"enabled": true});
    if let Some(breath_s) = breath_s {
        swim["breath_s"] = json!(breath_s);
    }
    s.run(
        "entity.add",
        &json!({"name": "Diver", "position": at, "components": [
            {"type": "character", "swim": swim},
            {"type": "health"},
            {"type": "tags", "tags": ["bubble"]}]}),
    )
    .unwrap();
    s
}

fn ticks(s: &mut Session, n: u32) {
    s.run("sim.step", &json!({"ticks": n})).unwrap();
}

/// The state of the character `name` in `sim.state`.
fn state_of(s: &mut Session, name: &str) -> Value {
    let id = s.current_world().find(name).unwrap().0;
    let state = s.run("sim.state", &json!({})).unwrap();
    let found = state["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!(id))
        .cloned()
        .unwrap_or(Value::Null);
    assert!(found.is_object(), "no character {name} in {state}");
    found
}

/// The state hash of the running world.
fn hash(s: &mut Session) -> Value {
    s.run("sim.state", &json!({})).unwrap()["hash"].clone()
}

/// `n` ticks one at a time: the events of them and the triggers they fired.
fn step_events(s: &mut Session, n: u32) -> (Vec<Value>, Vec<Value>) {
    let mut events = Vec::new();
    let mut fired = Vec::new();
    for _ in 0..n {
        let r = s.run("sim.step", &json!({"ticks": 1})).unwrap();
        events.extend(r["events"].as_array().into_iter().flatten().cloned());
        fired.extend(r["fired"].as_array().into_iter().flatten().cloned());
    }
    (events, fired)
}

/// Steps one tick at a time until `ready` holds, at most `max` ticks: the ticks it took, and
/// the events of them.
fn step_until(
    s: &mut Session,
    max: u32,
    mut ready: impl FnMut(&mut Session) -> bool,
) -> (u32, Vec<Value>) {
    let mut all = Vec::new();
    for n in 0..max {
        if ready(s) {
            return (n, all);
        }
        let (events, _) = step_events(s, 1);
        all.extend(events);
    }
    assert!(ready(s), "not ready after {max} ticks");
    (max, all)
}

/// The value of the variable `name` of the world being played.
fn var(s: &Session, name: &str) -> VarValue {
    s.current_world().vars[name].clone()
}

/// What the widget bound to `bind` reads in a `hud.state` answer; null without such a widget.
fn bound(hud: &Value, bind: &str) -> Value {
    hud["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["bind"] == bind)
        .map(|w| w["value"].clone())
        .unwrap_or(Value::Null)
}

/// Whether the widget bound to `bind` is drawn.
fn drawn(hud: &Value, bind: &str) -> bool {
    hud["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["bind"] == bind)
        .map(|w| w["drawn"] == json!(true))
        .unwrap_or(false)
}

#[test]
fn a_swimmer_dives_by_the_crouch_and_rises_by_the_jump_and_its_dive_is_said_and_hashed_only_while_a_breath_is_kept()
 {
    // A pond 6 m deep: the diver floats with its feet at 4.5. The same world where nobody
    // dives, tick for tick, is the hash to compare with.
    let mut s = pond_with_diver(6.0, [7.0, 4.5, 0.0], None);
    let mut calm = pond_with_diver(6.0, [7.0, 4.5, 0.0], None);
    // Placed at the level it floats at, it lands on it the tick after the next.
    ticks(&mut s, 2);
    ticks(&mut calm, 2);
    let d = state_of(&mut s, "Diver");
    assert_eq!(d["swimming"], true, "{d}");
    assert!(
        (d["position"][1].as_f64().unwrap() - 4.5).abs() < 1e-9,
        "{d}"
    );
    assert!(
        d.get("diving").is_none(),
        "no breath kept while it floats: {d}"
    );
    let e = s.run("entity.get", &json!({"id": "Diver"})).unwrap();
    assert!(e["body"].get("diving").is_none(), "{e}");
    assert_eq!(hash(&mut s), hash(&mut calm));

    // The crouch input takes it down at 1 m/s. Its eye goes under after 0.15 m: `dived`, once,
    // naming the diver and the water, with nothing else in it.
    s.run("sim.input", &json!({"entity": "Diver", "stance": "crouch"}))
        .unwrap();
    let (events, _) = step_events(&mut s, 60);
    ticks(&mut calm, 60);
    let dived: Vec<&Value> = events.iter().filter(|e| e["event"] == "dived").collect();
    assert_eq!(dived.len(), 1, "{events:?}");
    let diver = s.run("entity.get", &json!({"id": "Diver"})).unwrap()["id"].clone();
    let pond = s.run("entity.get", &json!({"id": "Pond"})).unwrap()["id"].clone();
    assert!(
        (11..=12).contains(&dived[0]["tick"].as_u64().unwrap()),
        "0.15 m at 1 m/s, nine or ten ticks after the crouch starts in tick 3: {:?}",
        dived[0]
    );
    assert_eq!(dived[0]["who"], diver, "{dived:?}");
    assert_eq!(dived[0]["target"], pond, "{dived:?}");
    assert_eq!(dived[0].as_object().unwrap().len(), 4, "{dived:?}");
    // A metre down: its eye 0.85 under the surface, and the breath spent from the tick it went
    // under.
    let d = state_of(&mut s, "Diver");
    assert!(
        (d["position"][1].as_f64().unwrap() - 3.5).abs() < 1e-9,
        "{d}"
    );
    assert_eq!(d["diving"]["under"], true, "{d}");
    let depth = d["diving"]["eye_depth_m"].as_f64().unwrap();
    assert!((depth - 0.85).abs() < 0.02, "{d}");
    assert_eq!(d["diving"]["breath_s"], 30.0, "the engine's breath: {d}");
    // (The tick it went under in, 11, to the 62nd: 52 ticks.)
    let left = d["diving"]["breath_left_s"].as_f64().unwrap();
    assert!((left - (30.0 - 52.0 / 60.0)).abs() < 0.03, "{d}");
    assert!((d["diving"]["share"].as_f64().unwrap() - left / 30.0).abs() < 1e-12);
    // `entity.get` says of its body what `sim.state` says.
    let e = s.run("entity.get", &json!({"id": "Diver"})).unwrap();
    assert_eq!(e["body"]["diving"], d["diving"], "{e}");
    assert_ne!(
        hash(&mut s),
        hash(&mut calm),
        "under water with a breath to lose is another state"
    );

    // On to the bed and five seconds there, then up by the jump input: 4.35 m at 1 m/s, and
    // out: `surfaced`, once.
    ticks(&mut s, 510);
    ticks(&mut calm, 510);
    let d = state_of(&mut s, "Diver");
    assert_eq!(d["position"][1], 0.0, "at the bed: {d}");
    assert!(
        (d["diving"]["eye_depth_m"].as_f64().unwrap() - 4.35).abs() < 1e-9,
        "{d}"
    );
    for s in [&mut s, &mut calm] {
        s.run(
            "sim.input",
            &json!({"entity": "Diver", "stance": "stand", "jump": true}),
        )
        .unwrap();
    }
    let (n, events) = step_until(&mut s, 400, |s| {
        state_of(s, "Diver")["diving"]["under"] == json!(false)
    });
    ticks(&mut calm, n);
    assert!((f64::from(n) - 261.0).abs() <= 3.0, "4.35 m at 1 m/s: {n}");
    assert_eq!(
        events.iter().filter(|e| e["event"] == "surfaced").count(),
        1
    );
    assert!(events.iter().all(|e| e["event"] != "dived"), "{events:?}");
    let (n, _) = step_until(&mut s, 20, |s| {
        (state_of(s, "Diver")["position"][1].as_f64().unwrap() - 4.5).abs() < 1e-9
    });
    ticks(&mut calm, n);
    // At the level it floats at, a swimmer with its breath to get back: which the hash counts.
    let d = state_of(&mut s, "Diver");
    let c = state_of(&mut calm, "Diver");
    assert_eq!(d["position"], c["position"], "{d} {c}");
    assert_eq!(d["swimming"], true, "{d}");
    assert_eq!(d["diving"]["under"], false, "{d}");
    assert!(
        d["diving"]["breath_left_s"].as_f64().unwrap() < 20.0,
        "{}",
        d["diving"]
    );
    assert!(c.get("diving").is_none(), "{c}");
    assert_ne!(
        hash(&mut s),
        hash(&mut calm),
        "a breath that is not whole is in the hash"
    );
    // Whole again: the same state as the run that never dived, to the bit.
    ticks(&mut s, 200);
    ticks(&mut calm, 200);
    let d = state_of(&mut s, "Diver");
    assert!(
        d.get("diving").is_none(),
        "nothing kept once it is whole: {d}"
    );
    assert_eq!(
        hash(&mut s),
        hash(&mut calm),
        "nothing of the dive is left in the state"
    );
}

#[test]
fn a_trigger_waits_for_dived_and_surfaced_by_who_and_target_and_refuses_what_is_not_theirs() {
    let mut s = flat();
    for (when, needles) in [
        (
            json!({"event": "dived", "min_speed_mps": 1}),
            &["min_speed_mps"][..],
        ),
        (json!({"event": "dove"}), &["dove"][..]),
        (json!({"event": "dived", "who": "tag:"}), &["when.who"][..]),
        (json!({"event": "surfaced", "speed": 1}), &["speed"][..]),
    ] {
        refuse(
            &mut s,
            "trigger.add",
            json!({"id": "t", "when": when,
                    "do": [{"command": "message.show", "params": {"text": "!"}}]}),
            needles,
        );
    }
    assert!(s.document().triggers.is_empty());
    // The pond of the diver, and another character besides, on the bank east of it (where its
    // head stays dry: a wader under water says `dived` too, since 2026-12-09): every filter a
    // `dived` and a `surfaced` take, none, the water area, and who (by name or tag).
    let mut s = pond_and_diver(6.0, [7.0, 4.5, 0.0], None);
    s.run(
        "entity.add",
        &json!({"name": "Other", "position": [16, 0, 5], "components": [{"type": "character"}]}),
    )
    .unwrap();
    for (id, when) in [
        ("any", json!({"event": "dived"})),
        ("pond", json!({"event": "dived", "target": "Pond"})),
        ("who", json!({"event": "dived", "who": "Diver"})),
        ("tagged", json!({"event": "dived", "who": "tag:bubble"})),
        ("elsewhere", json!({"event": "dived", "target": "Other"})),
        ("up", json!({"event": "surfaced"})),
        (
            "up_who",
            json!({"event": "surfaced", "who": "Diver", "target": "Pond"}),
        ),
        ("up_other", json!({"event": "surfaced", "who": "Other"})),
    ] {
        s.run("var.set", &json!({"name": id, "value": 0})).unwrap();
        s.run(
            "trigger.add",
            &json!({"id": id, "when": when, "once": false,
                    "do": [{"command": "var.set", "params": {"name": id, "add": 1}}]}),
        )
        .unwrap_or_else(|e| panic!("trigger {id}: {e}"));
    }
    // The round trip of the `when` through the file.
    let text = s.document().to_json().unwrap();
    assert!(text.contains(r#""event": "surfaced""#), "{text}");
    s.run("sim.start", &json!({})).unwrap();
    ticks(&mut s, 1);
    s.run("sim.input", &json!({"entity": "Diver", "stance": "crouch"}))
        .unwrap();
    let (events, fired) = step_events(&mut s, 120);
    s.run(
        "sim.input",
        &json!({"entity": "Diver", "stance": "stand", "jump": true}),
    )
    .unwrap();
    let (more, fired_more) = step_events(&mut s, 200);
    let mut all = events;
    all.extend(more);
    let mut fired_all = fired;
    fired_all.extend(fired_more);
    assert_eq!(all.iter().filter(|e| e["event"] == "dived").count(), 1);
    assert_eq!(all.iter().filter(|e| e["event"] == "surfaced").count(), 1);
    for (id, count) in [
        ("any", 1.0),
        ("pond", 1.0),
        ("who", 1.0),
        ("tagged", 1.0),
        ("elsewhere", 0.0),
        ("up", 1.0),
        ("up_who", 1.0),
        ("up_other", 0.0),
    ] {
        assert_eq!(var(&s, id), VarValue::Number(count), "{id}");
    }
    let dived = all.iter().find(|e| e["event"] == "dived").unwrap();
    let then: Vec<&str> = fired_all
        .iter()
        .filter(|f| f["tick"] == dived["tick"] && f["event"] == "dived")
        .map(|f| f["trigger"].as_str().unwrap())
        .collect();
    assert_eq!(then.len(), 4, "{fired_all:?}");
    assert!(
        fired_all.iter().all(|f| f["ok"] == json!(true)),
        "{fired_all:?}"
    );
}

#[test]
fn out_of_breath_it_goes_down_by_drowning_through_its_health() {
    // Two seconds of breath, then 100 health at 10 a second.
    let mut s = pond_with_diver(6.0, [7.0, 4.5, 0.0], Some(2.0));
    ticks(&mut s, 1);
    let e = s.run("entity.get", &json!({"id": "Diver"})).unwrap();
    assert_eq!(e["health"]["down"], false, "{e}");
    s.run("sim.input", &json!({"entity": "Diver", "stance": "crouch"}))
        .unwrap();
    let (n, events) = step_until(&mut s, 1500, |s| {
        s.run("entity.get", &json!({"id": "Diver"})).unwrap()["health"]["down"] == json!(true)
    });
    assert!(
        (f64::from(n) - 730.0).abs() <= 3.0,
        "the ticks it took to go under, two seconds of breath and ten of health: {n}"
    );
    let e = s.run("entity.get", &json!({"id": "Diver"})).unwrap();
    assert_eq!(e["health"]["down"], true, "{e}");
    assert_eq!(e["health"]["current"], 0.0, "{e}");
    let downs: Vec<&Value> = events.iter().filter(|e| e["event"] == "down").collect();
    assert_eq!(downs.len(), 1, "{events:?}");
    assert_eq!(downs[0]["who"], e["id"], "{downs:?}: its own author");
    assert_eq!(downs[0]["target"], e["id"], "{downs:?}");
    assert_eq!(downs[0]["cause"], "drowning", "{downs:?}");
    assert_eq!(downs[0]["delayed"], true, "no hit downed it: {downs:?}");
    assert!(downs[0].get("zone").is_none(), "{downs:?}");
    // Nothing more is lost and it goes down no second time. It rises as any body without an
    // input does, at the buoyancy speed and never in a tick, to where a body that is down
    // floats (`design/water.md`, *Diving and breath*): its chest at the surface, the level
    // `DROWNED_FLOAT_DEPTH_M` under it, and not where a living swimmer hangs, a metre and a
    // half under with its head below. (The tick it arrives in it still says it rises, as a
    // diver at its bed does; it rests the next.)
    let level = 6.0 - DROWNED_FLOAT_DEPTH_M;
    let (more, events) = step_until(&mut s, 900, |s| {
        let d = state_of(s, "Diver");
        (d["position"][1].as_f64().unwrap() - level).abs() < 1e-9
            && d["velocity"][1].as_f64().unwrap() == 0.0
    });
    // 5.7 m from the bed at half a metre a second is 684 ticks, and one to rest in.
    assert!(
        (684..=690).contains(&more),
        "from the bed to the surface at {DIVE_BUOYANCY_MPS} m/s, never in a tick: {more}"
    );
    assert!(events.iter().all(|e| e["event"] != "down"), "{events:?}");
    let e = s.run("entity.get", &json!({"id": "Diver"})).unwrap();
    assert_eq!(e["health"]["current"], 0.0, "{e}");
    let d = state_of(&mut s, "Diver");
    assert!(
        (d["position"][1].as_f64().unwrap() - level).abs() < 1e-9,
        "{d}"
    );
    assert!(
        (d["position"][1].as_f64().unwrap() - 4.5).abs() > 1.0,
        "not where a living swimmer hangs: {d}"
    );
    assert_eq!(d["swimming"], true, "{d}");
    assert_eq!(d["grounded"], true, "{d}");
}

#[test]
fn the_hud_reads_the_breath_of_a_diver_while_it_keeps_one() {
    let mut s = pond_with_diver(6.0, [7.0, 4.5, 0.0], None);
    let text = json!({"gamecraft_hud": 1, "id": "breath", "widgets": [
        {"kind": "bar", "bind": "breath.share", "range": [0, 1], "length": 0.2},
        {"kind": "text", "bind": "breath.left_s", "format": "{}"},
        {"kind": "text", "bind": "breath.eye_depth_m", "format": "{0}"},
        {"kind": "text", "bind": "breath.under", "format": "{0}"}]})
    .to_string();
    let profile = Profile::parse(&text, "breath.json").unwrap();
    s.set_hud_catalog(HudCatalog {
        profiles: vec![HudEntry {
            profile: Arc::new(profile),
            pack: None,
        }],
        default: None,
    });
    let hud = |s: &mut Session| {
        s.run("hud.state", &json!({"for": "Diver", "profile": "breath"}))
            .unwrap()
    };
    // Afloat with its breath whole: nothing to read, nothing drawn.
    let h = hud(&mut s);
    for bind in [
        "breath.share",
        "breath.left_s",
        "breath.eye_depth_m",
        "breath.under",
    ] {
        assert_eq!(bound(&h, bind), Value::Null, "{bind}: {h}");
        assert!(!drawn(&h, bind), "{bind}: {h}");
    }
    // Two metres down: the share of its breath, how long is left, how deep its eye is, and
    // that it is under: as `sim.state` says.
    s.run("sim.input", &json!({"entity": "Diver", "stance": "crouch"}))
        .unwrap();
    ticks(&mut s, 120);
    let h = hud(&mut s);
    let d = state_of(&mut s, "Diver")["diving"].clone();
    let share = bound(&h, "breath.share").as_f64().unwrap();
    assert!(
        (share - d["share"].as_f64().unwrap()).abs() < 1e-12,
        "{h} {d}"
    );
    assert!((share - (30.0 - 111.0 / 60.0) / 30.0).abs() < 1e-3, "{h}");
    let left = bound(&h, "breath.left_s").as_f64().unwrap();
    assert!(
        (left - d["breath_left_s"].as_f64().unwrap()).abs() < 1e-12,
        "{h} {d}"
    );
    assert!(
        (bound(&h, "breath.eye_depth_m").as_f64().unwrap() - 1.85).abs() < 0.02,
        "{h}"
    );
    assert_eq!(bound(&h, "breath.under"), json!(true), "{h}");
    for bind in [
        "breath.share",
        "breath.left_s",
        "breath.eye_depth_m",
        "breath.under",
    ] {
        assert!(drawn(&h, bind), "{bind}: {h}");
    }
    // Whole again: nothing.
    s.run(
        "sim.input",
        &json!({"entity": "Diver", "stance": "stand", "jump": true}),
    )
    .unwrap();
    ticks(&mut s, 500);
    let h = hud(&mut s);
    assert_eq!(bound(&h, "breath.share"), Value::Null, "{h}");
    assert!(!drawn(&h, "breath.left_s"), "{h}");
}

#[test]
fn a_bad_breath_is_refused_by_name_and_changes_nothing() {
    let mut s = flat();
    for (breath, needles) in [
        (json!(-1.0), &["character.swim.breath_s", "-1"][..]),
        (json!(0.05), &["character.swim.breath_s", "0.1 to 3600"][..]),
        (json!(3601.0), &["character.swim.breath_s"][..]),
    ] {
        refuse(
            &mut s,
            "entity.add",
            json!({"name": "Odd", "position": [7, 4.5, 0], "components": [
                {"type": "character", "swim": {"enabled": true, "breath_s": breath}}]}),
            needles,
        );
    }
    assert_eq!(s.document().entity_count(), 0);
    // A float depth the eye would be under the surface with says how diving works.
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Odd", "position": [7, 4.5, 0], "components": [
            {"type": "character", "swim": {"enabled": true, "float_depth_m": 1.7}}]}),
        &["character.swim.float_depth_m", "crouch"][..],
    );
    assert_eq!(s.document().entity_count(), 0);
}

#[test]
fn a_wader_with_its_head_under_water_is_said_to_dive_and_goes_down_by_drowning() {
    // Water 1.5 m deep, as deep as a character wades. In it `Wader`, a metre at the eye with
    // the `swim` block off and three seconds of breath, and `Tall`, two metres at the eye
    // without a block. Nobody swims and nobody gives an input: the first has its head under
    // water from the first tick, the second not.
    let mut s = flat();
    s.run(
        "water.add",
        &json!({"name": "Pond", "level_m": 1.5, "outline": [[2, -20], [12, -20], [12, 20], [2, 20]]}),
    )
    .unwrap();
    for (name, at, components) in [
        (
            "Wader",
            [7.0, 0.0, 0.0],
            json!([
                {"type": "character", "eye_height_m": 1.0, "height_m": 1.2,
                 "swim": {"enabled": false, "float_depth_m": 0.5, "breath_s": 3}},
                {"type": "health"},
                {"type": "tags", "tags": ["short"]}
            ]),
        ),
        (
            "Tall",
            [7.0, 0.0, 4.0],
            json!([
                {"type": "character", "eye_height_m": 2.0, "height_m": 2.2},
                {"type": "health"}
            ]),
        ),
    ] {
        s.run(
            "entity.add",
            &json!({"name": name, "position": at, "components": components}),
        )
        .unwrap();
    }
    for (id, when) in [
        ("any", json!({"event": "dived"})),
        ("who", json!({"event": "dived", "who": "Wader"})),
        ("tagged", json!({"event": "dived", "who": "tag:short"})),
        ("tall", json!({"event": "dived", "who": "Tall"})),
        (
            "drowned",
            json!({"event": "down", "who": "Wader", "target": "Wader"}),
        ),
    ] {
        s.run("var.set", &json!({"name": id, "value": 0})).unwrap();
        s.run(
            "trigger.add",
            &json!({"id": id, "when": when, "once": false,
                    "do": [{"command": "var.set", "params": {"name": id, "add": 1}}]}),
        )
        .unwrap_or_else(|e| panic!("trigger {id}: {e}"));
    }
    s.run("sim.start", &json!({})).unwrap();
    let (events, _) = step_events(&mut s, 1);
    // The first tick: `dived`, once, naming the wader and the water, though it does not swim.
    let dived: Vec<&Value> = events.iter().filter(|e| e["event"] == "dived").collect();
    assert_eq!(dived.len(), 1, "{events:?}");
    let wader = s.run("entity.get", &json!({"id": "Wader"})).unwrap()["id"].clone();
    let pond = s.run("entity.get", &json!({"id": "Pond"})).unwrap()["id"].clone();
    assert_eq!(dived[0]["who"], wader, "{dived:?}");
    assert_eq!(dived[0]["target"], pond, "{dived:?}");
    // `sim.state` says of the wader what it says of a diver: it does not swim (the block is
    // off), its eye is half a metre under the surface, and its breath is the block's, off as
    // it is. `entity.get` says the same of its body.
    let w = state_of(&mut s, "Wader");
    assert_eq!(w["swimming"], false, "{w}");
    assert_eq!(w["water_depth_m"], 1.5, "{w}");
    assert_eq!(w["diving"]["under"], true, "{w}");
    assert!(
        (w["diving"]["eye_depth_m"].as_f64().unwrap() - 0.5).abs() < 1e-9,
        "{w}"
    );
    assert_eq!(w["diving"]["breath_s"], 3.0, "{w}");
    let left = w["diving"]["breath_left_s"].as_f64().unwrap();
    assert!((left - (3.0 - 1.0 / 60.0)).abs() < 1e-9, "{w}");
    let e = s.run("entity.get", &json!({"id": "Wader"})).unwrap();
    assert_eq!(e["body"]["diving"], w["diving"], "{e}");
    // The tall one in the same water: nothing is said of it, and no trigger fired for it.
    let t = state_of(&mut s, "Tall");
    assert!(t.get("diving").is_none(), "{t}");
    let e = s.run("entity.get", &json!({"id": "Tall"})).unwrap();
    assert!(e["body"].get("diving").is_none(), "{e}");
    for (id, count) in [
        ("any", 1.0),
        ("who", 1.0),
        ("tagged", 1.0),
        ("tall", 0.0),
        ("drowned", 0.0),
    ] {
        assert_eq!(var(&s, id), VarValue::Number(count), "{id}");
    }
    // Three seconds of breath and ten of health: it goes down by drowning, as a diver does,
    // and the trigger on `down` fires for it. It never came out.
    let (n, more) = step_until(&mut s, 1500, |s| {
        s.run("entity.get", &json!({"id": "Wader"})).unwrap()["health"]["down"] == json!(true)
    });
    let mut all = events;
    all.extend(more);
    assert!(
        (f64::from(n) - 780.0).abs() <= 3.0,
        "three seconds of breath and ten of health: {n}"
    );
    let e = s.run("entity.get", &json!({"id": "Wader"})).unwrap();
    assert_eq!(e["health"]["down"], true, "{e}");
    assert_eq!(e["health"]["current"], 0.0, "{e}");
    let downs: Vec<&Value> = all.iter().filter(|e| e["event"] == "down").collect();
    assert_eq!(downs.len(), 1, "{all:?}");
    assert_eq!(downs[0]["who"], wader, "{downs:?}: its own author");
    assert_eq!(downs[0]["target"], wader, "{downs:?}");
    assert_eq!(downs[0]["cause"], "drowning", "{downs:?}");
    assert_eq!(downs[0]["delayed"], true, "{downs:?}");
    assert_eq!(var(&s, "drowned"), VarValue::Number(1.0));
    assert_eq!(all.iter().filter(|e| e["event"] == "dived").count(), 1);
    assert!(all.iter().all(|e| e["event"] != "surfaced"), "{all:?}");
    // The tall one: whole, on its feet, and nothing said of it.
    let e = s.run("entity.get", &json!({"id": "Tall"})).unwrap();
    assert_eq!(e["health"]["down"], false, "{e}");
    assert_eq!(e["health"]["current"], 100.0, "{e}");
    assert!(e["body"].get("diving").is_none(), "{e}");
}
