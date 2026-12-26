//! The AI commands (`docs/design/ai.md`): `ai.set` on the document and on the running world,
//! one character, a squad by tag and a character without a behaviour; `ai.inspect` with what
//! a behaviour knows and feels and the cover it chose; `query.cover` on the document and
//! while playing, by position, by entity and by the threats a behaviour knows; and what each
//! refuses, naming the parameter.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{playing, refuse, undo_depth};
use gamecraft_engine::Session;
use gamecraft_world::World;
use serde_json::{Value, json};

const PLAYER: u64 = 1;
const GUARD: u64 = 2;
const PATROL: u64 = 3;

/// A flat field in daylight: the player (blue) at [0, 20] facing north, a red guard at
/// [0, -20] facing south with a launcher, a red patrol 30 m east, and a wall 3 m wide, 2.2 m
/// high and 1 m thick 2.5 m east and 3 m north of the guard (beside the line to the player).
fn field() -> Session {
    let mut s = Session::new(World::new("Field", 5));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"));
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    run(
        "environment.set",
        json!({"time_of_day_h": 12, "mist": 0, "rain": 0}),
    );
    run(
        "entity.add",
        json!({"name": "Player", "at": [0, 20], "components": [
            {"type": "character"}, {"type": "health", "max": 1000000, "current": 1000000},
            {"type": "tags", "tags": ["player", "team:blue"]}]}),
    );
    run(
        "entity.add",
        json!({"name": "Guard", "at": [0, -20], "rotation_y_deg": 180, "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "launcher", "rate_s": 1},
            {"type": "behaviour", "mode": "guard", "team": "red", "reaction_s": 0.5},
            {"type": "tags", "tags": ["enemy", "squad", "team:red"]}]}),
    );
    run(
        "entity.add",
        json!({"name": "Patrol", "at": [30, -20], "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "behaviour", "mode": "patrol", "team": "red",
             "route": [[30, -20], [30, -40]]},
            {"type": "tags", "tags": ["enemy", "squad", "team:red"]}]}),
    );
    run(
        "entity.add",
        json!({"name": "Wall", "at": [2.5, -17], "components": [
            {"type": "shape", "kind": "box", "size": [3, 2.2, 1], "solid": true}]}),
    );
    s
}

fn ok(s: &mut Session, c: &str, p: Value) -> Value {
    s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"))
}

/// The `behaviour` component of an entity of the current world.
fn behaviour(s: &mut Session, id: u64) -> Value {
    let e = ok(s, "entity.get", json!({"id": id}));
    e["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "behaviour")
        .cloned()
        .expect("a behaviour")
}

#[test]
fn ai_set_changes_the_numbers_and_keeps_the_rest() {
    let mut s = field();
    let depth = undo_depth(&s);
    let answer = ok(
        &mut s,
        "ai.set",
        json!({"entity": "Guard", "skill": 0.8, "precision": 0.4, "spot_time_s": 2,
               "courage": 0.5, "cover_search_m": 10, "state": "aware"}),
    );
    let set = answer["set"].as_array().unwrap();
    assert_eq!(set.len(), 1);
    assert_eq!(set[0]["id"], GUARD);
    assert_eq!(set[0]["name"], "Guard");
    let b = &set[0]["behaviour"];
    assert_eq!(b["skill"], 0.8);
    assert_eq!(b["precision"], 0.4);
    assert_eq!(b["spot_time_s"], 2.0);
    assert_eq!(b["courage"], 0.5);
    assert_eq!(b["cover_search_m"], 10.0);
    assert_eq!(b["alertness"], "aware");
    assert_eq!(b["reaction_s"], 0.5, "the rest stays");
    // The document: the numbers are written, the defaults are not, the rest is kept.
    let doc = behaviour(&mut s, GUARD);
    assert_eq!(doc["skill"], 0.8);
    assert_eq!(doc["alertness"], "aware");
    assert_eq!(doc["team"], "red");
    assert_eq!(doc["mode"], "guard");
    assert_eq!(doc["reaction_s"], 0.5);
    assert!(
        doc.get("calm_s").is_none(),
        "a default is not written: {doc}"
    );
    assert_eq!(undo_depth(&s), depth + 1, "one undo step");
    // Nothing else moved.
    assert!(behaviour(&mut s, PATROL).get("skill").is_none());
    s.undo().unwrap();
    assert!(behaviour(&mut s, GUARD).get("skill").is_none());
}

#[test]
fn ai_set_takes_a_squad_by_tag_and_gives_a_behaviour_to_one_without() {
    let mut s = field();
    let answer = ok(
        &mut s,
        "ai.set",
        json!({"entity": "tag:squad", "courage": 0.9}),
    );
    let set = answer["set"].as_array().unwrap();
    assert_eq!(set.len(), 2, "{answer}");
    assert_eq!(set[0]["id"], GUARD);
    assert_eq!(set[1]["id"], PATROL);
    assert_eq!(behaviour(&mut s, GUARD)["courage"], 0.9);
    assert_eq!(behaviour(&mut s, PATROL)["courage"], 0.9);
    let route = behaviour(&mut s, PATROL)["route"]
        .as_array()
        .unwrap()
        .clone();
    let point = |i: usize, k: usize| route[i].as_array().unwrap()[k].as_f64().unwrap();
    assert_eq!(
        (point(0, 0), point(0, 1), point(1, 0), point(1, 1)),
        (30.0, -20.0, 30.0, -40.0),
        "the route stays"
    );
    // A character without a behaviour gets one with the defaults and the numbers.
    let answer = ok(
        &mut s,
        "ai.set",
        json!({"entity": ["Player"], "skill": 0.3}),
    );
    assert_eq!(answer["set"][0]["id"], PLAYER);
    let doc = behaviour(&mut s, PLAYER);
    assert_eq!(doc["skill"], 0.3);
    assert_eq!(doc["mode"], "idle");
}

#[test]
fn ai_set_refuses_what_it_cannot_set_naming_it() {
    let mut s = field();
    refuse(
        &mut s,
        "ai.set",
        json!({"entity": "Guard", "skill": 1.5}),
        &["`skill` is 1.5", "nearest: 1"],
    );
    refuse(
        &mut s,
        "ai.set",
        json!({"entity": "Guard", "cover_search_m": 250}),
        &["`cover_search_m` is 250"],
    );
    refuse(
        &mut s,
        "ai.set",
        json!({"entity": "Guard", "spot_time_s": -1}),
        &["`spot_time_s` is -1"],
    );
    refuse(
        &mut s,
        "ai.set",
        json!({"entity": "Guard", "state": "sleepy"}),
        &["`state` must be one of", "safe", "aware", "combat"],
    );
    refuse(
        &mut s,
        "ai.set",
        json!({"entity": "Guard"}),
        &["nothing to set", "skill", "state"],
    );
    refuse(&mut s, "ai.set", json!({"skill": 1}), &["missing `entity`"]);
    refuse(
        &mut s,
        "ai.set",
        json!({"entity": "Wall", "skill": 1}),
        &["`entity`", "Wall"],
    );
    refuse(
        &mut s,
        "ai.set",
        json!({"entity": "tag:nobody", "skill": 1}),
        &["no character has the tag"],
    );
}

#[test]
fn ai_set_works_on_the_running_world_and_inspect_shows_the_times_they_make() {
    let mut s = field();
    s.run("sim.start", &Value::Null).unwrap();
    let answer = ok(
        &mut s,
        "ai.set",
        json!({"entity": "Guard", "skill": 0.5, "spot_time_s": 2, "aim_error_mrad": 4, "aim_error_floor_mrad": 1,
               "aim_settle_s": 2}),
    );
    assert_eq!(answer["set"][0]["behaviour"]["skill"], 0.5);
    let before = ok(&mut s, "sim.state", json!({}));
    let hash_before = before["hash"].clone();
    // A query changes nothing.
    let v = ok(&mut s, "ai.inspect", json!({"entity": "Guard"}));
    let after = ok(&mut s, "sim.state", json!({}));
    assert_eq!(after["hash"], hash_before);
    assert_eq!(v["playing"], true);
    assert_eq!(v["id"], GUARD);
    assert_eq!(v["team"], "red");
    assert_eq!(v["behaviour"]["skill"], 0.5);
    assert_eq!(
        v["effective"]["reaction_s"],
        0.5 * 1.5,
        "skill 0.5: half as long again"
    );
    assert_eq!(
        v["effective"]["spot_time_s"], 3.0,
        "skill 0.5: half as long again"
    );
    assert_eq!(
        v["effective"]["aim_error_mrad"], 4.0,
        "not settled, not stressed"
    );
    assert_eq!(v["alertness"], "safe");
    assert_eq!(v["stress"], 0.0);
    assert_eq!(v["state"]["state"], "guard");
    assert!(v["cover"].is_null());
    assert_eq!(v["taken_over"], false);
    // It reacts to the player in view: after a few ticks it is alert, and knows it.
    ok(&mut s, "sim.step", json!({"ticks": 30}));
    let v = ok(&mut s, "ai.inspect", json!({"entity": "Guard"}));
    assert_eq!(v["alertness"], "combat", "{v}");
    assert_eq!(v["state"]["state"], "alert");
    let known = v["knowledge"].as_array().unwrap();
    assert_eq!(known.len(), 1, "{v}");
    assert_eq!(known[0]["entity"], PLAYER);
    assert_eq!(known[0]["name"], "Player");
    assert_eq!(known[0]["seen"], true);
    assert!(known[0]["knowledge"].as_f64().unwrap() > 0.25, "{v}");
    let at = known[0]["last_known"].as_array().unwrap();
    assert!(
        (at[0].as_f64().unwrap()).abs() < 1e-9 && (at[2].as_f64().unwrap() - 20.0).abs() < 1e-9
    );
    assert!(
        v["effective"]["aim_error_mrad"].as_f64().unwrap() < 4.0,
        "settling: {v}"
    );
    // The behaviour of the running world changed with it.
    let e = ok(&mut s, "entity.get", json!({"id": GUARD}));
    let b = e["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "behaviour")
        .unwrap();
    assert_eq!(b["skill"], 0.5);
}

/// Sixteen guards who see the player at once: more searches for cover than one tick has lines
/// for (`ai::COVER_RAYS_PER_TICK`).
#[test]
fn ai_inspect_says_who_waits_his_turn_for_cover_and_a_save_keeps_the_turn() {
    let mut s = field();
    let quiet = ok(&mut s, "ai.inspect", json!({"entity": "Guard"}));
    assert!(quiet.get("waits_for_cover_since").is_none(), "{quiet}");
    for i in 0..16 {
        let x = -24 + 3 * i;
        ok(
            &mut s,
            "entity.add",
            json!({"name": format!("Man {i}"), "at": [x, -24], "rotation_y_deg": 180,
                   "components": [
                {"type": "character"}, {"type": "health"}, {"type": "launcher", "rate_s": 1},
                {"type": "behaviour", "mode": "guard", "team": "red", "reaction_s": 0,
                 "spot_time_s": 0.1, "cover_search_m": 15}]}),
        );
        ok(
            &mut s,
            "entity.add",
            json!({"name": format!("Low wall {i}"), "at": [x, -28], "components": [
                {"type": "shape", "kind": "box", "size": [2, 1.8, 0.4], "solid": true}]}),
        );
    }
    s.run("sim.start", &Value::Null).unwrap();
    let mut waits = None;
    for _ in 0..300 {
        ok(&mut s, "sim.step", json!({"ticks": 1}));
        waits = (0..16).find_map(|i| {
            let name = format!("Man {i}");
            let v = ok(&mut s, "ai.inspect", json!({"entity": name}));
            Some((name, v.get("waits_for_cover_since")?.as_u64()?))
        });
        if waits.is_some() {
            break;
        }
    }
    let (name, since) = waits.expect("somebody waits his turn");
    let state = |s: &Session| s.live().map(|sim| (sim.tick(), sim.state_hash())).unwrap();
    // He began to wait in the step just made, which decided at the tick before it.
    assert_eq!(since + 1, state(&s).0);
    // Saved, loaded into a fresh session and played on: the same turn, the same states.
    let save = ok(&mut s, "sim.save", json!({}));
    let mut loaded = Session::new(World::new("fresh", 0));
    ok(&mut loaded, "sim.load", json!({"save": save}));
    let v = ok(&mut loaded, "ai.inspect", json!({"entity": name}));
    assert_eq!(v["waits_for_cover_since"], since, "{v}");
    for _ in 0..60 {
        assert_eq!(state(&s), state(&loaded));
        ok(&mut s, "sim.step", json!({"ticks": 1}));
        ok(&mut loaded, "sim.step", json!({"ticks": 1}));
    }
    assert_eq!(state(&s), state(&loaded));
}

#[test]
fn ai_inspect_shows_the_cover_a_behaviour_chose_and_refuses_what_is_not_a_character() {
    let mut s = field();
    ok(
        &mut s,
        "ai.set",
        json!({"entity": "Guard", "cover_search_m": 10, "spot_time_s": 1, "reaction_s": 0}),
    );
    s.run("sim.start", &Value::Null).unwrap();
    // While editing nothing ran: the running parts were null before the start (checked by
    // the next test); now it notices the player within a few ticks and chooses its cover.
    ok(&mut s, "sim.step", json!({"ticks": 5}));
    let v = ok(&mut s, "ai.inspect", json!({"entity": "Guard"}));
    let c = &v["cover"];
    assert!(!c.is_null(), "{v}");
    assert_eq!(c["phase"], "move", "{c}");
    assert_eq!(c["protection"], 1.0);
    // Why it moves, and that the player it runs from sees it on the way.
    assert_eq!(c["why"], "to_cover", "{c}");
    assert_eq!(c["seen_by"], json!([PLAYER]), "{c}");
    assert!(
        c["point"][2].as_f64().unwrap() < -17.0,
        "north of the wall: {c}"
    );
    assert!(!c["peek"].is_null(), "{c}");
    assert!(c["left_s"].as_f64().unwrap() <= 15.0);
    // A behaviour that sets none of the numbers knows nothing.
    let v = ok(&mut s, "ai.inspect", json!({"entity": "Patrol"}));
    assert!(v["alertness"].is_null(), "{v}");
    assert!(v["knowledge"].as_array().unwrap().is_empty());
    refuse(
        &mut s,
        "ai.inspect",
        json!({"entity": "Wall"}),
        &["not a character"],
    );
    refuse(&mut s, "ai.inspect", json!({"entity": 99}), &["entity"]);
    refuse(&mut s, "ai.inspect", json!({}), &["missing `entity`"]);
}

#[test]
fn ai_inspect_while_editing_has_null_running_parts() {
    let mut s = field();
    ok(
        &mut s,
        "ai.set",
        json!({"entity": "Guard", "skill": 0.7, "spot_time_s": 2}),
    );
    let v = ok(&mut s, "ai.inspect", json!({"entity": "Guard"}));
    assert_eq!(v["playing"], false);
    assert_eq!(v["behaviour"]["skill"], 0.7);
    assert_eq!(v["effective"]["spot_time_s"], 2.6);
    assert_eq!(v["effective"]["reaction_s"], 0.5 * 1.3);
    for key in ["state", "alertness", "stress", "cover"] {
        assert!(v[key].is_null(), "{key}: {v}");
    }
    assert!(v["knowledge"].as_array().unwrap().is_empty());
    let v = ok(&mut s, "ai.inspect", json!({"entity": "Player"}));
    assert!(v["behaviour"].is_null(), "{v}");
    assert!(v["effective"].is_null());
    assert_eq!(v["team"], "blue");
}

#[test]
fn query_cover_by_position_and_by_entity_best_first() {
    let mut s = field();
    // A character standing where the guard stands, hiding from a point where the player is.
    let v = ok(
        &mut s,
        "query.cover",
        json!({"position": [0, 0, -20], "threat": [0, 1.17, 20], "radius_m": 6}),
    );
    let from = v["from"].as_array().unwrap();
    assert_eq!(from.len(), 3);
    assert!((from[2].as_f64().unwrap() + 20.0).abs() < 1e-9, "{from:?}");
    assert_eq!(v["radius_m"], 6.0);
    assert!(v["threats"][0]["entity"].is_null());
    let t = v["threats"][0]["point"].as_array().unwrap();
    assert!((t[2].as_f64().unwrap() - 20.0).abs() < 1e-9);
    assert!((t[1].as_f64().unwrap() - 1.17).abs() < 1e-9);
    let all = v["candidates"].as_array().unwrap();
    let best = &all[0];
    assert_eq!(best["protection"], 1.0, "{v}");
    assert_eq!(best["reachable"], true);
    assert!(!best["peek"].is_null(), "{best}");
    assert!(
        best["point"][2].as_f64().unwrap() < -16.5,
        "behind the wall from the threat: {best}"
    );
    assert!(
        all.iter()
            .any(|c| c["source"] == "solid" && c["protection"] == 1.0),
        "a point around the wall: {v}"
    );
    let scores: Vec<f64> = v["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["score"].as_f64().unwrap())
        .collect();
    assert!(scores.windows(2).all(|w| w[0] >= w[1]), "{scores:?}");
    assert!(v["count"].as_u64().unwrap() <= 64);
    // By entity: the threat's chest while playing, the character's own posture for the eyes.
    s.run("sim.start", &Value::Null).unwrap();
    ok(&mut s, "sim.step", json!({"ticks": 2}));
    let v = ok(
        &mut s,
        "query.cover",
        json!({"entity": "Guard", "threat": "Player", "radius_m": 6}),
    );
    assert_eq!(v["threats"][0]["entity"], PLAYER);
    let chest = v["threats"][0]["point"].as_array().unwrap();
    assert!((chest[2].as_f64().unwrap() - 20.0).abs() < 0.5, "{chest:?}");
    assert_eq!(v["candidates"][0]["protection"], 1.0);
    // Left out, the threats the behaviour knows of, once it knows any.
    refuse(
        &mut s,
        "query.cover",
        json!({"entity": "Guard"}),
        &["missing `threat`"],
    );
    ok(
        &mut s,
        "ai.set",
        json!({"entity": "Guard", "cover_search_m": 6, "spot_time_s": 1}),
    );
    ok(&mut s, "sim.step", json!({"ticks": 20}));
    let v = ok(&mut s, "query.cover", json!({"entity": "Guard"}));
    assert_eq!(v["radius_m"], 6.0, "the behaviour's cover_search_m");
    assert_eq!(v["threats"][0]["entity"], PLAYER);
    assert_eq!(v["candidates"][0]["protection"], 1.0, "{v}");
    // The limit and the default radius.
    let v = ok(
        &mut s,
        "query.cover",
        json!({"position": [0, 0, -20], "threat": [0, 1.17, 20], "limit": 3}),
    );
    assert_eq!(v["candidates"].as_array().unwrap().len(), 3);
    assert_eq!(v["radius_m"], 15.0);
    assert!(v["count"].as_u64().unwrap() >= 3);
}

#[test]
fn query_cover_refuses_what_makes_no_sense_naming_it() {
    let mut s = field();
    refuse(
        &mut s,
        "query.cover",
        json!({"entity": "Guard", "position": [0, 0, 0], "threat": [0, 1, 20]}),
        &["not both"],
    );
    refuse(
        &mut s,
        "query.cover",
        json!({"threat": [0, 1, 20]}),
        &["missing `entity`"],
    );
    refuse(
        &mut s,
        "query.cover",
        json!({"position": [0, 0, 0], "threat": "Guard", "radius_m": 101}),
        &["`radius_m` is 101"],
    );
    refuse(
        &mut s,
        "query.cover",
        json!({"position": [0, 0, 0], "threat": [0, 1, 20], "limit": 0}),
        &["`limit` is 0"],
    );
    refuse(
        &mut s,
        "query.cover",
        json!({"position": [0, 0, 0], "threat": [0, 1, 20], "limit": 65}),
        &["`limit` is 65"],
    );
    refuse(
        &mut s,
        "query.cover",
        json!({"entity": "Wall", "threat": [0, 1, 20]}),
        &["not a character"],
    );
    refuse(
        &mut s,
        "query.cover",
        json!({"entity": "Guard", "threat": "Guard"}),
        &["the character itself"],
    );
    refuse(
        &mut s,
        "query.cover",
        json!({"position": [0, 0, 0], "threat": true}),
        &["`threat` is true"],
    );
    refuse(
        &mut s,
        "query.cover",
        json!({"position": [0, 0, 0], "threat": "Nobody"}),
        &["`threat`"],
    );
}

#[test]
fn query_cover_agrees_on_the_document_and_in_the_running_world() {
    let mut s = field();
    let ask = json!({"position": [0, 0, -20], "threat": [0, 1.17, 20], "radius_m": 6});
    let document = ok(&mut s, "query.cover", ask.clone());
    s.run("sim.start", &Value::Null).unwrap();
    let running = ok(&mut s, "query.cover", ask);
    assert_eq!(document["candidates"], running["candidates"]);
    assert_eq!(document["count"], running["count"]);
}

#[test]
fn the_examples_of_the_example_world_run() {
    let mut s = playing();
    for (c, p) in [
        (
            "ai.set",
            json!({"entity": "Scout", "skill": 0.8, "precision": 0.4, "spot_time_s": 2, "courage": 0.5,
                   "held_after_s": 0.5, "held_tries": 1}),
        ),
        ("ai.inspect", json!({"entity": "Scout"})),
        (
            "query.cover",
            json!({"entity": "Scout", "threat": [0, 1.5, -30]}),
        ),
    ] {
        ok(&mut s, c, p);
    }
}

/// A shrub of the library 2.5 m wide and tall: 4 per metre (`it/concealment.rs`).
const BUSH: &str = "cornus-alba";

#[test]
fn ai_set_takes_the_concealment_and_patrol_numbers() {
    let mut s = field();
    let answer = ok(
        &mut s,
        "ai.set",
        json!({"entity": "Guard", "concealment_weight": 0.8, "concealed_fire_range_m": 35,
               "wounded_below": 0.5, "close_fight_m": 12, "cover_tries": 1,
               "wary_at": "combat", "alert_at": "combat", "wary_pace": 0.7, "wary_pause_s": 3,
               "wary_s": 40}),
    );
    let b = &answer["set"][0]["behaviour"];
    assert_eq!(b["concealment_weight"], 0.8);
    assert_eq!(b["concealed_fire_range_m"], 35.0);
    assert_eq!(b["wounded_below"], 0.5);
    assert_eq!(b["close_fight_m"], 12.0);
    assert_eq!(b["cover_tries"], 1);
    assert_eq!(b["wary_at"], "combat");
    assert_eq!(b["alert_at"], "combat");
    assert_eq!(b["wary_pace"], 0.7);
    assert_eq!(b["wary_pause_s"], 3.0);
    assert_eq!(b["wary_s"], 40.0);
    assert_eq!(b["reaction_s"], 0.5, "the rest stays");
    // The document: what differs from the default is written, a default is not.
    let doc = behaviour(&mut s, GUARD);
    assert_eq!(doc["concealment_weight"], 0.8);
    assert_eq!(doc["concealed_fire_range_m"], 35.0);
    assert_eq!(doc["wounded_below"], 0.5);
    assert_eq!(doc["close_fight_m"], 12.0);
    assert_eq!(doc["cover_tries"], 1);
    assert_eq!(doc["wary_at"], "combat");
    assert!(
        doc.get("alert_at").is_none(),
        "combat is the default: {doc}"
    );
    assert_eq!(doc["wary_pace"], 0.7);
    assert_eq!(doc["wary_pause_s"], 3.0);
    assert_eq!(doc["wary_s"], 40.0);
    // A threshold set at its default writes nothing.
    ok(
        &mut s,
        "ai.set",
        json!({"entity": "Patrol", "wary_at": "aware"}),
    );
    let doc = behaviour(&mut s, PATROL);
    assert!(doc.get("wary_at").is_none(), "{doc}");
    assert!(doc.get("concealment_weight").is_none(), "{doc}");
    assert_eq!(doc["route"].as_array().unwrap().len(), 2, "kept");
}

#[test]
fn ai_set_refuses_what_it_cannot_set_of_them_naming_it() {
    let mut s = field();
    for (params, needles) in [
        (
            json!({"entity": "Guard", "concealment_weight": 1.5}),
            &["`concealment_weight` is 1.5"][..],
        ),
        (
            json!({"entity": "Guard", "concealed_fire_range_m": -1}),
            &["`concealed_fire_range_m` is -1"][..],
        ),
        (
            json!({"entity": "Guard", "wounded_below": 1.2}),
            &["`wounded_below` is 1.2"][..],
        ),
        (
            json!({"entity": "Guard", "close_fight_m": -3}),
            &["`close_fight_m` is -3"][..],
        ),
        (
            json!({"entity": "Guard", "cover_tries": 11}),
            &["`cover_tries` is 11"][..],
        ),
        (
            json!({"entity": "Guard", "cover_tries": 1.5}),
            &["`cover_tries` is 1.5", "whole number"][..],
        ),
        (
            json!({"entity": "Guard", "wary_pace": 0.1}),
            &["`wary_pace` is 0.1"][..],
        ),
        (
            json!({"entity": "Guard", "wary_pause_s": -2}),
            &["`wary_pause_s` is -2"][..],
        ),
        (
            json!({"entity": "Guard", "wary_s": 5000}),
            &["`wary_s` is 5000"][..],
        ),
        (
            json!({"entity": "Guard", "wary_at": "sleepy"}),
            &[
                "`wary_at` must be one of",
                "safe",
                "aware",
                "combat",
                "sleepy",
            ][..],
        ),
        (
            json!({"entity": "Guard", "alert_at": "sleepy"}),
            &[
                "`alert_at` must be one of",
                "safe",
                "aware",
                "combat",
                "sleepy",
            ][..],
        ),
        // Alert from safe under a patrol that is wary from aware: refused, naming the threshold.
        (
            json!({"entity": "Guard", "alert_at": "safe"}),
            &["behaviour.alert_at"][..],
        ),
        (
            json!({"entity": "Guard", "wary_at": "combat", "alert_at": "aware"}),
            &["behaviour.alert_at"][..],
        ),
    ] {
        refuse(&mut s, "ai.set", params, needles);
    }
    // One that works on its own: wary only from combat.
    ok(
        &mut s,
        "ai.set",
        json!({"entity": "Guard", "wary_at": "combat"}),
    );
}

#[test]
fn ai_inspect_shows_a_patrol_mode_and_what_makes_it_wary() {
    // A red patrol walking north and south 30 m east of the origin, and a gun on a post
    // firing east, away from it: nothing for it to see.
    let mut s = Session::new(World::new("Field", 9));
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
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Gun", "at": [30, 0], "components": [{"type": "launcher", "sound_range_m": 400}]}),
    );
    let patrol = ok(
        &mut s,
        "entity.add",
        json!({"name": "Patrol", "at": [30, -20], "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "behaviour", "mode": "patrol", "team": "red", "route": [[30, -20], [30, -30]],
             "spot_time_s": 1, "wary_s": 10}]}),
    )["id"]
        .as_u64()
        .unwrap();
    // While editing the running parts are null.
    let v = ok(&mut s, "ai.inspect", json!({"entity": "Patrol"}));
    assert!(v["patrol"].is_null(), "{v}");
    assert_eq!(v["behaviour"]["wary_s"], 10.0);
    assert_eq!(v["behaviour"]["wary_at"], "aware");
    s.run("sim.start", &Value::Null).unwrap();
    ok(&mut s, "sim.step", json!({"ticks": 5}));
    let v = ok(&mut s, "ai.inspect", json!({"entity": patrol}));
    assert_eq!(v["patrol"]["mode"], "calm", "{v}");
    assert!(v["patrol"]["noise"].is_null());
    assert_eq!(v["patrol"]["pause_left_s"], 0.0);
    ok(&mut s, "sim.fire", json!({"entity": "Gun", "yaw_deg": -90}));
    ok(&mut s, "sim.step", json!({"ticks": 3}));
    let v = ok(&mut s, "ai.inspect", json!({"entity": "Patrol"}));
    assert_eq!(v["patrol"]["mode"], "wary", "{v}");
    assert!(v["patrol"]["pause_left_s"].as_f64().unwrap() > 0.0, "{v}");
    let noise = v["patrol"]["noise"].as_array().expect("where it heard it");
    assert!(
        (noise[0].as_f64().unwrap() - 30.0).abs() < 1e-9,
        "{noise:?}"
    );
    assert!(noise[2].as_f64().unwrap().abs() < 1e-9, "{noise:?}");
    assert_eq!(
        v["state"]["state"], "patrol",
        "a wary patrol keeps its route"
    );
    assert_eq!(v["alertness"], "aware");
    // A query changes nothing.
    let before = ok(&mut s, "sim.state", json!({}));
    ok(&mut s, "ai.inspect", json!({"entity": "Patrol"}));
    assert_eq!(ok(&mut s, "sim.state", json!({}))["hash"], before["hash"]);
    // Ten seconds on the shot is forgotten.
    ok(&mut s, "sim.step", json!({"ticks": 620}));
    let v = ok(&mut s, "ai.inspect", json!({"entity": "Patrol"}));
    assert_eq!(v["patrol"]["mode"], "calm", "{v}");
    assert!(v["patrol"]["noise"].is_null(), "{v}");
    // A character with other numbers is no patrol.
    let mut other = field();
    ok(
        &mut other,
        "ai.set",
        json!({"entity": "Guard", "spot_time_s": 1}),
    );
    other.run("sim.start", &Value::Null).unwrap();
    ok(&mut other, "sim.step", json!({"ticks": 5}));
    let v = ok(&mut other, "ai.inspect", json!({"entity": "Guard"}));
    assert!(!v["alertness"].is_null(), "{v}");
    assert!(v["patrol"].is_null(), "a guard has no patrol mode: {v}");
}

#[test]
fn ai_inspect_and_query_cover_show_concealment() {
    // A red guard at the origin with the numbers and a 10 m search for cover, a blue soldier
    // 60 m to the north, and a bush 3 m east of the guard.
    let mut s = Session::new(World::new("Field", 7));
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
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Hider", "at": [0, 0], "components": [
            {"type": "character"}, {"type": "health", "max": 1000000, "current": 1000000},
            {"type": "behaviour", "mode": "guard", "team": "red", "reaction_s": 0,
             "spot_time_s": 0.5, "cover_search_m": 10},
            {"type": "tags", "tags": ["team:red"]}]}),
    );
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Blue", "at": [0, -60], "rotation_y_deg": 180, "components": [
            {"type": "character"}, {"type": "health", "max": 1000000, "current": 1000000},
            {"type": "tags", "tags": ["team:blue"]}]}),
    );
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Bush", "at": [3, 0], "components": [{"type": "plant", "species": BUSH}]}),
    );
    // On the document: the bush is a candidate that conceals and does not protect, and every
    // candidate says how much the plants take away.
    let ask = json!({"entity": "Hider", "threat": [0, 1.17, -60], "radius_m": 6});
    let v = ok(&mut s, "query.cover", ask.clone());
    let candidates = v["candidates"].as_array().unwrap();
    assert!(
        candidates.iter().all(|c| c.get("concealment").is_some()),
        "{v}"
    );
    let bush = candidates
        .iter()
        .find(|c| c["source"] == "plant")
        .expect("the bush is a candidate");
    assert_eq!(bush["protection"], 0.0);
    assert!(bush["concealment"].as_f64().unwrap() > 0.9, "{bush}");
    assert!(
        (bush["point"][0].as_f64().unwrap() - 3.0).abs() < 1e-6,
        "{bush}"
    );
    // A behaviour that gives the leaves nothing: no plant is a candidate.
    ok(
        &mut s,
        "ai.set",
        json!({"entity": "Hider", "concealment_weight": 0}),
    );
    let v = ok(&mut s, "query.cover", ask.clone());
    assert!(
        v["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["source"] != "plant"),
        "{v}"
    );
    ok(
        &mut s,
        "ai.set",
        json!({"entity": "Hider", "concealment_weight": 0.5}),
    );
    // Playing: it hides in the bush, and the cover it chose says what hides it.
    s.run("sim.start", &Value::Null).unwrap();
    ok(&mut s, "sim.step", json!({"ticks": 150}));
    let v = ok(&mut s, "ai.inspect", json!({"entity": "Hider"}));
    let c = &v["cover"];
    assert!(!c.is_null(), "{v}");
    assert_eq!(c["phase"], "hide", "{c}");
    assert_eq!(c["protection"], 0.0, "{c}");
    assert!(c["concealment"].as_f64().unwrap() > 0.9, "{c}");
    assert!((c["point"][0].as_f64().unwrap() - 3.0).abs() < 1e-6, "{c}");
    assert!(v["patrol"].is_null(), "a guard has no patrol mode: {v}");
    // While playing, the query asks with the behaviour's weight too.
    let running = ok(&mut s, "query.cover", ask);
    assert!(
        running["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["source"] == "plant" && c["concealment"].as_f64().unwrap() > 0.9),
        "{running}"
    );
}

/// `crouch_when_wary` is set on its own and answers, is written to the document only when
/// true, shows in `ai.inspect`, and has a wary patrol ask for the crouch until it is calm
/// again (2026-12-08).
#[test]
fn ai_set_takes_crouch_when_wary_and_a_wary_patrol_crouches() {
    let mut s = Session::new(World::new("Field", 19));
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
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Gun", "at": [60, 10], "components": [{"type": "launcher", "sound_range_m": 400}]}),
    );
    let patrol = ok(
        &mut s,
        "entity.add",
        json!({"name": "Patrol", "at": [0, 0], "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "behaviour", "mode": "patrol", "team": "red", "route": [[0, 0], [0, -6]],
             "crouch_when_wary": true}]}),
    )["id"]
        .as_u64()
        .unwrap();
    let doc = behaviour(&mut s, patrol);
    assert_eq!(doc["crouch_when_wary"], true, "{doc}");
    let v = ok(&mut s, "ai.inspect", json!({"entity": patrol}));
    assert_eq!(v["behaviour"]["crouch_when_wary"], true, "{v}");
    // Setting it false writes nothing, and the answer says so.
    let answer = ok(
        &mut s,
        "ai.set",
        json!({"entity": "Patrol", "crouch_when_wary": false}),
    );
    assert_eq!(answer["set"][0]["behaviour"]["crouch_when_wary"], false);
    let doc = behaviour(&mut s, patrol);
    assert!(doc.get("crouch_when_wary").is_none(), "{doc}");
    ok(
        &mut s,
        "ai.set",
        json!({"entity": "Patrol", "crouch_when_wary": true}),
    );
    refuse(
        &mut s,
        "ai.set",
        json!({"entity": "Patrol", "crouch_when_wary": "yes"}),
        &["`crouch_when_wary` must be boolean"],
    );
    let stance = |s: &mut Session| {
        let answer = ok(s, "sim.state", json!({}));
        answer["characters"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == patrol)
            .unwrap_or_else(|| panic!("{answer}"))["stance"]
            .clone()
    };
    s.run("sim.start", &Value::Null).unwrap();
    ok(&mut s, "sim.step", json!({"ticks": 5}));
    assert_eq!(stance(&mut s), "stand", "calm: it stands");
    // The flag alone is one of the numbers: a patrol with it knows its enemies gradually.
    let v = ok(&mut s, "ai.inspect", json!({"entity": patrol}));
    assert!(!v["alertness"].is_null(), "{v}");
    ok(&mut s, "sim.fire", json!({"entity": "Gun", "yaw_deg": -90}));
    // Half a second: wary at once, and the body the time to sink into the crouch.
    ok(&mut s, "sim.step", json!({"ticks": 30}));
    let v = ok(&mut s, "ai.inspect", json!({"entity": patrol}));
    assert_eq!(v["patrol"]["mode"], "wary", "{v}");
    assert_eq!(stance(&mut s), "crouch", "wary: it crouches");
    ok(&mut s, "sim.step", json!({"ticks": 600}));
    assert_eq!(
        stance(&mut s),
        "crouch",
        "wary for as long as it remembers the shot"
    );
    ok(&mut s, "sim.step", json!({"ticks": 420}));
    assert_eq!(stance(&mut s), "stand", "calm again");
}

/// A hedge as a wall and a fallen trunk as cover (`design/ai.md`, *Cover*, 2026-12-08): nine
/// hedge segments a metre apart are one cover to `query.cover`, with the places behind the
/// row as `source: "hedge"`; a solid cylinder on its side is a trunk, whose places come as
/// `source: "trunk"` with the `stance` that fits under it; and `ai.inspect` says both, and
/// says `source` and `stance` of no other cover (so that every text it hashed stays).
#[test]
fn query_cover_knows_a_hedge_and_a_fallen_trunk() {
    let mut s = Session::new(World::new("Lines", 9));
    ok(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    ok(
        &mut s,
        "environment.set",
        json!({"wind_speed_mps": 0, "mist": 0, "rain": 0}),
    );
    for i in 0..9 {
        ok(
            &mut s,
            "entity.add",
            json!({"name": format!("Hedge {i}"), "at": [i - 16, -3], "components": [
                {"type": "plant", "species": "carpinus-hedge"}]}),
        );
    }
    let log = ok(
        &mut s,
        "entity.add",
        json!({"name": "Log", "position": [15, 0.25, -3], "roll_deg": 90, "components": [
            {"type": "shape", "kind": "cylinder", "size": [0.5, 6, 0.5], "solid": true}]}),
    )["id"]
        .as_u64()
        .unwrap();
    let behaviour = json!({"type": "behaviour", "mode": "guard", "team": "red", "view_range_m": 100,
                           "reaction_s": 0, "spot_time_s": 0, "cover_search_m": 12,
                           "engage_range_m": 200, "calm_s": 600});
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Hider", "at": [-6, 0], "components": [
            {"type": "character"}, {"type": "health"}, behaviour.clone(),
            {"type": "tags", "tags": ["team:red"]}]}),
    );
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Lier", "at": [12, 0], "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "launcher", "muzzle_velocity_mps": 800, "rate_s": 1}, behaviour,
            {"type": "tags", "tags": ["team:red"]}]}),
    );
    for (name, x) in [("Blue west", -6), ("Blue east", 12)] {
        ok(
            &mut s,
            "entity.add",
            json!({"name": name, "at": [x, -50], "rotation_y_deg": 180, "components": [
                {"type": "character"}, {"type": "health", "max": 1000000, "current": 1000000},
                {"type": "tags", "tags": ["team:blue"]}]}),
        );
    }
    // The hedge: one place behind every segment, all of the hedge, concealed by the leaves
    // and protected by nothing; none of the segments on its own.
    let at_hedge = json!({"position": [-6, 0, 0], "threat": [-6, 1.6, -50], "radius_m": 12});
    let v = ok(&mut s, "query.cover", at_hedge.clone());
    let all = v["candidates"].as_array().unwrap();
    let hedge: Vec<&Value> = all.iter().filter(|c| c["source"] == "hedge").collect();
    assert_eq!(hedge.len(), 9, "{v}");
    assert!(
        hedge.iter().all(|c| c["stance"] == "stand"
            && c["protection"] == 0.0
            && c["concealment"].as_f64().unwrap() > 0.9),
        "{v}"
    );
    assert!(all.iter().all(|c| c["source"] != "plant"), "{v}");
    assert_eq!(all[0]["source"], "hedge", "{v}");
    let z = all[0]["point"][2].as_f64().unwrap();
    assert!((-2.3..=-1.9).contains(&z), "behind the row: {v}");
    // The log: the places behind it are for a lying body, and the best is straight ahead.
    let at_log = json!({"position": [12, 0, 0], "threat": [12, 1.6, -50], "radius_m": 10});
    let v = ok(&mut s, "query.cover", at_log.clone());
    let all = v["candidates"].as_array().unwrap();
    let trunks: Vec<&Value> = all.iter().filter(|c| c["source"] == "trunk").collect();
    assert_eq!(trunks.len(), 7, "{v}");
    assert!(
        trunks
            .iter()
            .all(|c| c["stance"] == "prone" && c["protection"] == 1.0 && c["protected_by"] == log),
        "{v}"
    );
    assert_eq!(all[0]["source"], "trunk", "{v}");
    assert!(
        (all[0]["point"][0].as_f64().unwrap() - 12.0).abs() < 0.6,
        "{v}"
    );
    assert!(!all[0]["peek"].is_null(), "it stands up there to fire: {v}");
    // While playing, the answers are the same as on the document.
    let document_hedge = ok(&mut s, "query.cover", at_hedge.clone());
    let document_log = ok(&mut s, "query.cover", at_log.clone());
    s.run("sim.start", &Value::Null).unwrap();
    ok(&mut s, "sim.step", json!({"ticks": 2}));
    assert_eq!(
        ok(&mut s, "query.cover", at_hedge)["candidates"],
        document_hedge["candidates"]
    );
    assert_eq!(
        ok(&mut s, "query.cover", at_log)["candidates"],
        document_log["candidates"]
    );
    // Both guards took their cover within a second, and ai.inspect says where it comes from:
    // the hider's conceals behind the hedge (no stance: it stands), the lier's is behind the
    // trunk, for a lying body.
    ok(&mut s, "sim.step", json!({"ticks": 60}));
    let v = ok(&mut s, "ai.inspect", json!({"entity": "Hider"}));
    assert_eq!(v["cover"]["source"], "hedge", "{v}");
    assert!(v["cover"].get("stance").is_none(), "standing: {v}");
    assert!(v["cover"]["protection"] == 0.0 && v["cover"]["concealment"].as_f64().unwrap() > 0.9);
    let v = ok(&mut s, "ai.inspect", json!({"entity": "Lier"}));
    assert_eq!(v["cover"]["source"], "trunk", "{v}");
    assert_eq!(v["cover"]["stance"], "prone", "{v}");
    assert_eq!(v["cover"]["protection"], 1.0, "{v}");
    // A cover behind a wall says neither, as every cover always did.
    let mut w = field();
    ok(
        &mut w,
        "ai.set",
        json!({"entity": "Guard", "cover_search_m": 10, "spot_time_s": 1, "reaction_s": 0}),
    );
    w.run("sim.start", &Value::Null).unwrap();
    ok(&mut w, "sim.step", json!({"ticks": 5}));
    let v = ok(&mut w, "ai.inspect", json!({"entity": "Guard"}));
    assert!(!v["cover"].is_null(), "{v}");
    assert!(v["cover"].get("source").is_none(), "{v}");
    assert!(v["cover"].get("stance").is_none(), "{v}");
}

/// `crouch_when_wary` on a guard (2026-12-11): `ai.set` takes it on the document and on the
/// running world, `ai.inspect` shows it and still says a guard has no patrol mode, a value
/// that is not a boolean is refused naming the parameter, and a guard that hears a shot
/// crouches while it is wary, until it is calm again.
#[test]
fn ai_set_takes_crouch_when_wary_for_a_guard_and_a_wary_guard_crouches() {
    let mut s = Session::new(World::new("Field", 19));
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
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Gun", "at": [60, 10], "components": [{"type": "launcher", "sound_range_m": 400}]}),
    );
    let guard = ok(
        &mut s,
        "entity.add",
        json!({"name": "Guard", "at": [0, 0], "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "behaviour", "mode": "guard", "team": "red", "reaction_s": 0}]}),
    )["id"]
        .as_u64()
        .unwrap();
    let doc = behaviour(&mut s, guard);
    assert!(doc.get("crouch_when_wary").is_none(), "{doc}");
    // On the document: set on its own, answered, written, and the rest of the behaviour kept.
    let answer = ok(
        &mut s,
        "ai.set",
        json!({"entity": "Guard", "crouch_when_wary": true}),
    );
    assert_eq!(answer["set"][0]["behaviour"]["crouch_when_wary"], true);
    let doc = behaviour(&mut s, guard);
    assert_eq!(doc["crouch_when_wary"], true, "{doc}");
    assert_eq!(doc["mode"], "guard", "the rest stays: {doc}");
    let v = ok(&mut s, "ai.inspect", json!({"entity": guard}));
    assert_eq!(v["behaviour"]["crouch_when_wary"], true, "{v}");
    assert!(v["patrol"].is_null(), "a guard has no patrol mode: {v}");
    // A value that is not a boolean is refused, naming the parameter.
    refuse(
        &mut s,
        "ai.set",
        json!({"entity": "Guard", "crouch_when_wary": "yes"}),
        &["`crouch_when_wary` must be boolean"],
    );
    refuse(
        &mut s,
        "ai.set",
        json!({"entity": "Guard", "crouch_when_wary": 1}),
        &["`crouch_when_wary` must be boolean"],
    );
    let stance = |s: &mut Session| {
        let answer = ok(s, "sim.state", json!({}));
        answer["characters"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == guard)
            .unwrap_or_else(|| panic!("{answer}"))["stance"]
            .clone()
    };
    // Playing: wary from a shot, it crouches while it searches towards it. On the running
    // world the flag is taken off again, and it stands from then on. The flag was the only
    // one of the AI numbers this behaviour set: from then on it uses none, so the simulation
    // keeps no alertness for it (`alertness` is null) and the search it began goes on.
    s.run("sim.start", &Value::Null).unwrap();
    ok(&mut s, "sim.step", json!({"ticks": 5}));
    assert_eq!(stance(&mut s), "stand", "calm: it stands");
    ok(&mut s, "sim.fire", json!({"entity": "Gun", "yaw_deg": -90}));
    ok(&mut s, "sim.step", json!({"ticks": 30}));
    let v = ok(&mut s, "ai.inspect", json!({"entity": guard}));
    assert_eq!(v["alertness"], "aware", "{v}");
    assert!(v["patrol"].is_null(), "a guard has no patrol mode: {v}");
    assert_eq!(stance(&mut s), "crouch", "wary: it crouches");
    ok(
        &mut s,
        "ai.set",
        json!({"entity": "Guard", "crouch_when_wary": false}),
    );
    ok(&mut s, "sim.step", json!({"ticks": 15}));
    let v = ok(&mut s, "ai.inspect", json!({"entity": guard}));
    assert_eq!(v["behaviour"]["crouch_when_wary"], false, "{v}");
    assert!(
        v["alertness"].is_null(),
        "no numbers left: no alertness: {v}"
    );
    assert_eq!(v["state"]["state"], "search", "it goes on looking: {v}");
    assert_eq!(stance(&mut s), "stand", "no flag: no crouch");
}
