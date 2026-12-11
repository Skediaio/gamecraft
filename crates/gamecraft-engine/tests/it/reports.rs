//! What was seen, in words (`docs/design/ai.md`, *Teams*, *Reporting what was seen*): a
//! `report` event carries its words by key (`key`, `args`, `text` in the language in use,
//! `direction`), a trigger on it relays them as a message by key with `$report`, a script
//! with `event.key` and `event.args`, `trigger.add` refuses `$report` where it has no value,
//! and `ai.reports` lists the reports of the run. And a contact is **reported again when it
//! changed** (2026-12-11): the same event with `again` (`moved`, `count` or `down`), by the
//! numbers of the team.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::Session;
use gamecraft_world::World;
use serde_json::{Value, json};

const PLAYER: u64 = 1;
const GUARD: u64 = 2;

/// A flat field in daylight: the player (blue) at [0, 20] and a red guard at [0, -20]
/// facing south, straight at the player 40 m away, that sees 100 m and uses the AI numbers (a
/// precision of 0.5: not the default), knowing an enemy at first sight (a spot time of 0).
/// The player is south of the guard (+Z), so the reports say south.
fn field() -> Session {
    let mut s = Session::new(World::new("Field", 11));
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
            {"type": "character"}, {"type": "health"},
            {"type": "tags", "tags": ["player", "team:blue"]}]}),
    );
    run(
        "entity.add",
        json!({"name": "Guard", "at": [0, -20], "rotation_y_deg": 180, "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "behaviour", "mode": "guard", "team": "red", "reaction_s": 0.5,
             "view_range_m": 100, "spot_time_s": 0, "precision": 0.5}]}),
    );
    s
}

fn ok(s: &mut Session, c: &str, p: Value) -> Value {
    s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"))
}

/// The `report` events among the events of a step's answer.
fn reports(step: &Value) -> Vec<Value> {
    step["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == "report")
        .cloned()
        .collect()
}

#[test]
fn a_report_event_carries_its_words_by_key_in_the_language_in_use() {
    let mut s = field();
    ok(&mut s, "sim.start", Value::Null);
    let step = ok(&mut s, "sim.step", json!({"ticks": 3}));
    let said = reports(&step);
    assert_eq!(said.len(), 1, "{}", step["events"]);
    let r = &said[0];
    assert_eq!(
        (
            r["entity"].as_u64(),
            r["enemy"].as_u64(),
            r["count"].as_u64()
        ),
        (Some(GUARD), Some(PLAYER), Some(1)),
        "{r}"
    );
    assert!(r.get("team").is_none(), "a behaviour on its own: {r}");
    assert!(
        (r["bearing_deg"].as_f64().unwrap() - 180.0).abs() < 1e-9
            && (r["distance_m"].as_f64().unwrap() - 40.0).abs() < 1e-6,
        "{r}"
    );
    assert_eq!(r["place"], Value::Null, "in the open");
    assert_eq!(r["direction"], json!("south"));
    // The words: by key, with the reporter's name, the count and the distance rounded to
    // ten metres; `text` in the language in use (English, the default).
    assert_eq!(r["key"], json!("report.sighting.south"));
    assert_eq!(
        r["args"],
        json!({"who": "Guard", "count": 1, "distance": 40}),
        "{r}"
    );
    assert_eq!(r["text"], json!("Guard: 1 enemy, 40 m, south"), "{r}");
    // The same report in Flemish, once the language in use is set: the words are resolved
    // when they are listed, from the key and the arguments.
    ok(&mut s, "ui.setting", json!({"lang": "nl-BE"}));
    let listed = ok(&mut s, "ai.reports", json!({}));
    assert_eq!(
        listed,
        json!({"reports": [{
            "tick": r["tick"], "event": "report", "entity": GUARD, "enemy": PLAYER,
            "position": r["position"], "count": 1, "bearing_deg": r["bearing_deg"],
            "distance_m": r["distance_m"], "place": null, "direction": "south",
            "key": "report.sighting.south",
            "args": {"who": "Guard", "count": 1, "distance": 40},
            "text": "Guard: 1 vijand, 40 m, zuid",
        }]}),
        "listed anew in the language in use: {listed}"
    );
    // A second enemy 15 m from the guard: the guard reports it too (once per enemy), with
    // the plural, how many it sees now and the nearest enemy's distance rounded to ten
    // metres; in the language set, Flemish.
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Mate", "at": [0, -5], "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "tags", "tags": ["team:blue"]}]}),
    );
    let step = ok(&mut s, "sim.step", json!({"ticks": 3}));
    let said = reports(&step);
    assert_eq!(said.len(), 1, "{}", step["events"]);
    assert_eq!(said[0]["entity"], json!(GUARD), "{said:?}");
    assert_eq!(said[0]["count"], json!(2), "{said:?}");
    assert_eq!(said[0]["key"], json!("report.sighting.south"));
    assert_eq!(
        said[0]["text"],
        json!("Guard: 2 vijanden, 20 m, zuid"),
        "{}",
        said[0]
    );
    let listed = ok(&mut s, "ai.reports", json!({}));
    assert_eq!(listed["reports"].as_array().unwrap().len(), 2);
    assert_eq!(
        listed["reports"][0]["text"],
        json!("Guard: 1 vijand, 40 m, zuid")
    );
    ok(&mut s, "ui.setting", json!({"lang": "en"}));
    let listed = ok(&mut s, "ai.reports", json!({}));
    assert_eq!(
        listed["reports"][1]["text"],
        json!("Guard: 2 enemies, 20 m, south")
    );
}

#[test]
fn a_report_names_the_place_in_its_words() {
    let mut s = field();
    // A named yard the player stands in.
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Yard", "at": [0, 20], "components": [
            {"type": "zone", "shape": "circle", "radius_m": 30}]}),
    );
    ok(&mut s, "sim.start", Value::Null);
    let step = ok(&mut s, "sim.step", json!({"ticks": 3}));
    let said = reports(&step);
    assert_eq!(said.len(), 1, "{}", step["events"]);
    let r = &said[0];
    assert_eq!(r["place"]["name"], json!("Yard"), "{r}");
    let yard = ok(&mut s, "entity.get", json!({"id": "Yard"}))["id"]
        .as_u64()
        .unwrap();
    assert_eq!(r["place"], json!({"entity": yard, "name": "Yard"}), "{r}");
    assert_eq!(r["key"], json!("report.sighting_at.south"));
    assert_eq!(
        r["args"],
        json!({"who": "Guard", "count": 1, "distance": 40, "place": "Yard"})
    );
    assert_eq!(
        r["text"],
        json!("Guard: 1 enemy at Yard, 40 m, south"),
        "{r}"
    );
}

#[test]
fn a_trigger_on_a_report_relays_its_words_as_a_message_by_key() {
    let mut s = field();
    ok(
        &mut s,
        "trigger.add",
        json!({"id": "radio", "when": {"event": "report", "who": "Guard", "target": "Player"},
               "do": [{"command": "var.set", "params": {"name": "heard", "add": 1}},
                      {"command": "message.show", "params": {"to": "tag:player", "role": "friend",
                                                             "text": "$report", "seconds": 8}}]}),
    );
    ok(
        &mut s,
        "trigger.add",
        json!({"id": "never", "when": {"event": "report", "who": "Player"},
               "do": [{"command": "var.set", "params": {"name": "never", "add": 1}}]}),
    );
    ok(&mut s, "sim.start", Value::Null);
    let step = ok(&mut s, "sim.step", json!({"ticks": 3}));
    assert!(
        step["fired"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["trigger"] == "radio" && f["ok"] == true),
        "{}",
        step["fired"]
    );
    let state = ok(&mut s, "sim.state", json!({"hash": false, "for": "Player"}));
    let messages = state["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 1, "{state}");
    assert_eq!(
        messages[0]["text"],
        json!("Guard: 1 enemy, 40 m, south"),
        "{state}"
    );
    assert_eq!(messages[0]["key"], json!("report.sighting.south"));
    assert_eq!(
        messages[0]["args"],
        json!({"who": "Guard", "count": 1, "distance": 40})
    );
    assert_eq!(messages[0]["role"], json!("friend"));
    assert_eq!(messages[0]["recipients"], json!([PLAYER]));
    assert!(matches!(
        s.current_world().vars["heard"],
        gamecraft_world::VarValue::Number(n) if n == 1.0
    ));
    assert_eq!(s.current_world().vars.get("never"), None);
    // The player plays in Flemish: the same notice, by key, in Flemish.
    ok(&mut s, "ui.setting", json!({"lang": "nl-BE"}));
    let state = ok(&mut s, "sim.state", json!({"hash": false, "for": "Player"}));
    assert_eq!(
        state["messages"][0]["text"],
        json!("Guard: 1 vijand, 40 m, zuid")
    );
    let hud = ok(&mut s, "hud.state", json!({"for": "Player"}));
    assert_eq!(
        hud["notices"][0]["text"],
        json!("Guard: 1 vijand, 40 m, zuid"),
        "{hud}"
    );
    assert_eq!(hud["notices"][0]["key"], json!("report.sighting.south"));
}

#[test]
fn a_script_on_a_report_relays_its_key_and_arguments() {
    let mut s = field();
    ok(
        &mut s,
        "script.add",
        json!({"id": "radio", "when": {"event": "report"},
               "source": "emit(\"message.show\", #{\"to\": \"tag:player\", \"role\": \"friend\", \
                          \"text\": #{\"key\": event.key, \"args\": event.args}});"}),
    );
    ok(&mut s, "sim.start", Value::Null);
    let step = ok(&mut s, "sim.step", json!({"ticks": 3}));
    assert!(
        step["fired"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["script"] == "radio" && f["ok"] == true),
        "{}",
        step["fired"]
    );
    let state = ok(&mut s, "sim.state", json!({"hash": false, "for": "Player"}));
    assert_eq!(
        state["messages"][0]["text"],
        json!("Guard: 1 enemy, 40 m, south"),
        "{state}"
    );
    assert_eq!(state["messages"][0]["key"], json!("report.sighting.south"));
}

#[test]
fn trigger_add_refuses_a_report_placeholder_where_it_has_no_value() {
    let mut s = field();
    // Another event: there is no report to say.
    let e = s
        .run(
            "trigger.add",
            &json!({"id": "a", "when": {"event": "contact"},
                   "do": [{"command": "message.show", "params": {"text": "$report"}}]}),
        )
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("`$report`") && e.contains("`contact` event"),
        "{e}"
    );
    // Not a message's text.
    let e = s
        .run(
            "trigger.add",
            &json!({"id": "b", "when": {"event": "report"},
                   "do": [{"command": "var.set", "params": {"name": "x", "value": "$report"}}]}),
        )
        .unwrap_err()
        .to_string();
    assert!(e.contains("`$report`") && e.contains("`value`"), "{e}");
    // Nested in the text.
    let e = s
        .run(
            "trigger.add",
            &json!({"id": "c", "when": {"event": "report"},
                   "do": [{"command": "message.show", "params": {"text": {"key": "$report"}}}]}),
        )
        .unwrap_err()
        .to_string();
    assert!(e.contains("`$report`") && e.contains("whole value"), "{e}");
    // In a message it is right.
    ok(
        &mut s,
        "trigger.add",
        json!({"id": "d", "when": {"event": "report"},
               "do": [{"command": "message.show", "params": {"text": "$report"}}]}),
    );
}

#[test]
fn ai_reports_lists_the_reports_of_a_character_or_of_a_team_and_refuses_an_unknown_entity() {
    let mut s = field();
    // Nothing is said before a simulation runs.
    assert_eq!(ok(&mut s, "ai.reports", json!({})), json!({"reports": []}));
    let team = ok(
        &mut s,
        "team.add",
        json!({"name": "Squad", "members": ["Guard"]}),
    )["team"]["id"]
        .as_u64()
        .unwrap();
    ok(&mut s, "sim.start", Value::Null);
    ok(&mut s, "sim.step", json!({"ticks": 3}));
    let all = ok(&mut s, "ai.reports", json!({}));
    let reports = all["reports"].as_array().unwrap();
    assert_eq!(reports.len(), 1, "{all}");
    assert_eq!(reports[0]["event"], json!("report"));
    assert_eq!(reports[0]["team"], json!(team));
    assert_eq!(
        (reports[0]["entity"].as_u64(), reports[0]["enemy"].as_u64()),
        (Some(GUARD), Some(PLAYER))
    );
    assert_eq!(reports[0]["text"], json!("Guard: 1 enemy, 40 m, south"));
    // By the character that said it, and by its team; another character has none.
    let by_guard = ok(&mut s, "ai.reports", json!({"entity": "Guard"}));
    assert_eq!(by_guard, all);
    let by_team = ok(&mut s, "ai.reports", json!({"entity": team}));
    assert_eq!(by_team, all);
    assert_eq!(
        ok(&mut s, "ai.reports", json!({"entity": "Player"})),
        json!({"reports": []})
    );
    // An unknown entity is refused, naming the parameter.
    let e = s
        .run("ai.reports", &json!({"entity": "Nobody"}))
        .unwrap_err()
        .to_string();
    assert!(e.contains("`entity`") && e.contains("Nobody"), "{e}");
    // Unknown parameters are refused as everywhere.
    let e = s
        .run("ai.reports", &json!({"who": 3}))
        .unwrap_err()
        .to_string();
    assert!(e.contains("`who`"), "{e}");
}

#[test]
fn a_contact_is_reported_again_when_it_changed_with_its_words_and_its_reason() {
    // (2026-12-11) The team's numbers say when: here a move of 20 m and a clock of a second.
    let mut s = field();
    let team = ok(
        &mut s,
        "team.add",
        json!({"name": "Squad", "members": ["Guard"], "report_moved_m": 20,
               "report_every_s": 1}),
    )["team"]["id"]
        .as_u64()
        .unwrap();
    ok(&mut s, "sim.start", Value::Null);
    let step = ok(&mut s, "sim.step", json!({"ticks": 3}));
    let first = reports(&step);
    assert_eq!(first.len(), 1, "{}", step["events"]);
    assert!(
        first[0].get("again").is_none(),
        "a first sighting says no reason: {}",
        first[0]
    );
    // The player moves 25 m: farther than the team's 20 m. Said again, as a move, by the same
    // member, with the same words by key (the distance is the new one) and the reason.
    ok(&mut s, "entity.set", json!({"id": PLAYER, "at": [0, 45]}));
    let step = ok(&mut s, "sim.step", json!({"ticks": 120}));
    let said = reports(&step);
    let again: Vec<&Value> = said.iter().filter(|r| r.get("again").is_some()).collect();
    assert_eq!(again.len(), 1, "{}", step["events"]);
    let r = again[0];
    assert_eq!(
        (
            r["again"].as_str(),
            r["entity"].as_u64(),
            r["enemy"].as_u64(),
            r["team"].as_u64(),
            r["count"].as_u64()
        ),
        (
            Some("moved"),
            Some(GUARD),
            Some(PLAYER),
            Some(team),
            Some(1)
        ),
        "{r}"
    );
    assert_eq!(r["direction"], json!("south"), "{r}");
    assert_eq!(r["key"], json!("report.sighting.south"), "{r}");
    let distance = ((r["distance_m"].as_f64().unwrap() / 10.0).round() * 10.0) as u64;
    assert!(
        (65..=75).contains(&distance),
        "65 m from the guard, rounded to ten: {r}"
    );
    assert_eq!(r["args"]["distance"], json!(distance), "{r}");
    assert_eq!(
        r["text"],
        json!(format!("Guard: 1 enemy, {distance} m, south"))
    );
    // Listed with the reason, in Flemish too; the first sighting without one.
    ok(&mut s, "ui.setting", json!({"lang": "nl-BE"}));
    let listed = ok(&mut s, "ai.reports", json!({"entity": team}));
    let both = listed["reports"].as_array().unwrap();
    assert_eq!(both.len(), 2, "{listed}");
    assert!(both[0].get("again").is_none(), "{listed}");
    assert_eq!(both[1]["again"], json!("moved"));
    assert_eq!(
        both[1]["text"],
        json!(format!("Guard: 1 vijand, {distance} m, zuid"))
    );
    ok(&mut s, "ui.setting", json!({"lang": "en"}));
    // The player goes down where it stands: said once, as a down, naming the enemy and where
    // it lies, with how many the guard sees standing; nothing more about it.
    ok(
        &mut s,
        "entity.set_component",
        json!({"id": PLAYER, "component": {"type": "health", "current": 0}}),
    );
    let step = ok(&mut s, "sim.step", json!({"ticks": 120}));
    let said = reports(&step);
    let downs: Vec<&Value> = said.iter().filter(|r| r["again"] == "down").collect();
    assert_eq!(downs.len(), 1, "{}", step["events"]);
    assert_eq!(
        (downs[0]["enemy"].as_u64(), downs[0]["count"].as_u64()),
        (Some(PLAYER), Some(0)),
        "{}",
        downs[0]
    );
    assert_eq!(
        downs[0]["text"],
        json!(format!("Guard: 0 enemies, {distance} m, south")),
        "{}",
        downs[0]
    );
    let step = ok(&mut s, "sim.step", json!({"ticks": 120}));
    assert!(
        reports(&step).is_empty(),
        "nothing more: {}",
        step["events"]
    );
    let all = ok(&mut s, "ai.reports", json!({}))["reports"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(all, 3);
}
