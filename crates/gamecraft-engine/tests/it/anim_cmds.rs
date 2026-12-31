//! Playing a clip by name: `anim.play`, `anim.stop`, `anim.playing`, the `clip_ended` event,
//! the triggers and scripts that play a clip or wait for its end, and the journal.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::Session;
use gamecraft_world::{ModelClip, VarValue, World};
use serde_json::{Value, json};

const PLAYER: u64 = 1;

/// A flat field with the player (tagged `player`) wearing the mannequin, and a crate.
fn field() -> Session {
    let mut s = Session::new(World::new("Field", 3));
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
        json!({"name": "Player", "at": [0, 20], "components": [
            {"type": "character"},
            {"type": "model", "asset": "characters/mannequin.glb"},
            {"type": "tags", "tags": ["player"]}]}),
    );
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Crate", "at": [4, 20], "components": [
            {"type": "model", "asset": "props/crate.glb"}]}),
    );
    s
}

fn ok(s: &mut Session, c: &str, p: Value) -> Value {
    s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"))
}

fn err(s: &mut Session, c: &str, p: Value) -> String {
    s.run(c, &p)
        .expect_err(&format!("{c} {p}: the command refuses"))
        .to_string()
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// The events of a step without the periodic `tick` events of the scripts.
fn without_ticks(step: &Value) -> Value {
    Value::Array(
        step["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["event"] != "tick")
            .cloned()
            .collect(),
    )
}

/// A weight is kept as a 32-bit float (what the picture blends with).
fn near_weight(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

/// What the player plays, as `anim.playing` says: the one entry.
fn play_of(s: &mut Session) -> Value {
    let listed = ok(s, "anim.playing", json!({"entity": PLAYER}));
    let plays = listed["playing"].as_array().unwrap();
    assert_eq!(plays.len(), 1, "{listed}");
    plays[0].clone()
}

/// The mannequin's clips, as a host hands them over.
fn mannequin_clips() -> gamecraft_world::ModelClips {
    [
        (
            "characters/mannequin.glb".to_string(),
            vec![
                ModelClip {
                    name: "wave".into(),
                    duration_s: 2.0,
                    loops: false,
                    fall: None,
                },
                ModelClip {
                    name: "walk".into(),
                    duration_s: 1.0,
                    loops: true,
                    fall: None,
                },
                ModelClip {
                    name: "cheer".into(),
                    duration_s: 1.0,
                    loops: false,
                    fall: None,
                },
            ],
        ),
        ("props/crate.glb".to_string(), Vec::new()),
    ]
    .into_iter()
    .collect()
}

#[test]
fn a_clip_plays_by_name_on_the_simulation_clock_fades_and_ends_with_an_event() {
    let mut s = field();
    let error = err(
        &mut s,
        "anim.play",
        json!({"entity": "Player", "clip": "wave"}),
    );
    assert!(error.contains("no simulation is running"), "{error}");
    ok(&mut s, "sim.start", json!({}));
    assert_eq!(
        ok(&mut s, "anim.playing", json!({})),
        json!({"playing": []})
    );

    // A second, half a second in, a quarter out: the answer says where it starts.
    let r = ok(
        &mut s,
        "anim.play",
        json!({"entity": "Player", "clip": "wave", "duration_s": 1.0,
               "blend_in_s": 0.5, "blend_out_s": 0.25, "layer": "arms"}),
    );
    assert_eq!(
        r,
        json!({
            "entity": PLAYER,
            "clip": "wave",
            "layer": "arms",
            "loop": false,
            "time_s": 0.0,
            "elapsed_s": 0.0,
            "duration_s": 1.0,
            "progress": 0.0,
            "weight": 0.0,
            "phase": "fading_in",
            "ends_at_s": 1.0,
            "left_s": null,
            "replaced": null,
        }),
        "{r}"
    );
    let state = ok(&mut s, "sim.state", json!({}));
    assert_eq!(state["clips"][0]["clip"], "wave", "sim.state lists it");

    // A quarter in: half its weight.
    ok(&mut s, "sim.step", json!({"ticks": 15}));
    let p = play_of(&mut s);
    assert!(near(p["time_s"].as_f64().unwrap(), 0.25), "{p}");
    assert!(near_weight(p["weight"].as_f64().unwrap(), 0.5), "{p}");
    assert_eq!(p["phase"], "fading_in");
    assert!(near(p["progress"].as_f64().unwrap(), 0.25), "{p}");
    // Half in: full weight.
    ok(&mut s, "sim.step", json!({"ticks": 15}));
    let p = play_of(&mut s);
    assert!(near_weight(p["weight"].as_f64().unwrap(), 1.0), "{p}");
    assert_eq!(p["phase"], "holding");
    assert!(p["left_s"].is_null(), "{p}");
    // The last quarter: it leaves; at 0.9 s it has a tenth left.
    ok(&mut s, "sim.step", json!({"ticks": 24}));
    let p = play_of(&mut s);
    assert!(near(p["time_s"].as_f64().unwrap(), 0.9), "{p}");
    assert!(near_weight(p["weight"].as_f64().unwrap(), 0.4), "{p}");
    assert_eq!(p["phase"], "fading_out");
    assert!(near(p["left_s"].as_f64().unwrap(), 0.1), "{p}");
    // At its end it is gone, and the event says so.
    let step = ok(&mut s, "sim.step", json!({"ticks": 6}));
    assert_eq!(
        step["events"],
        json!([{"tick": 60, "event": "clip_ended", "who": PLAYER, "clip": "wave", "reason": "ended"}]),
        "{step}"
    );
    assert_eq!(
        ok(&mut s, "anim.playing", json!({"entity": PLAYER})),
        json!({"playing": []})
    );
    assert_eq!(ok(&mut s, "sim.state", json!({}))["clips"], json!([]));
}

#[test]
fn a_looping_clip_plays_until_it_is_stopped_and_then_fades_out() {
    let mut s = field();
    ok(&mut s, "sim.start", json!({}));
    let r = ok(
        &mut s,
        "anim.play",
        json!({"entity": "Player", "clip": "dance", "loop": true, "duration_s": 1.0,
               "blend_in_s": 0.0, "blend_out_s": 0.2, "layer": "body"}),
    );
    assert_eq!(r["loop"], true);
    assert!(r["duration_s"].is_null() && r["progress"].is_null(), "{r}");
    assert!(r["ends_at_s"].is_null(), "it never ends by itself: {r}");
    assert!(
        near_weight(r["weight"].as_f64().unwrap(), 1.0),
        "no fade in: {r}"
    );
    // It starts over: past its length it is still there, with the time going on.
    ok(&mut s, "sim.step", json!({"seconds": 1.5}));
    let p = play_of(&mut s);
    assert_eq!(p["clip"], "dance");
    assert!(near(p["time_s"].as_f64().unwrap(), 1.5), "{p}");
    assert!(p["ends_at_s"].is_null(), "{p}");
    // Stopped: it leaves over its fade-out, and the event says it was stopped.
    let stopped = ok(&mut s, "anim.stop", json!({"entity": "Player"}));
    assert_eq!(
        stopped,
        json!({"entity": PLAYER, "clip": "dance", "state": "stopping", "over_s": 0.2}),
        "{stopped}"
    );
    let p = play_of(&mut s);
    assert_eq!(p["phase"], "fading_out");
    assert!(near_weight(p["weight"].as_f64().unwrap(), 1.0), "{p}");
    assert!(near(p["ends_at_s"].as_f64().unwrap(), 1.7), "{p}");
    assert!(near(p["left_s"].as_f64().unwrap(), 0.2), "{p}");
    // Stopping again changes nothing.
    assert_eq!(
        ok(&mut s, "anim.stop", json!({"entity": "Player"})),
        stopped
    );
    let step = ok(&mut s, "sim.step", json!({"ticks": 6}));
    assert!(step["events"].as_array().unwrap().is_empty(), "{step}");
    assert!(
        near_weight(play_of(&mut s)["weight"].as_f64().unwrap(), 0.5),
        "half out"
    );
    let step = ok(&mut s, "sim.step", json!({"ticks": 6}));
    assert_eq!(
        step["events"],
        json!([{"tick": 102, "event": "clip_ended", "who": PLAYER, "clip": "dance",
                "reason": "stopped"}]),
        "{step}"
    );
    assert_eq!(
        ok(&mut s, "anim.playing", json!({})),
        json!({"playing": []})
    );
    // Nothing plays: stopping changes nothing.
    assert_eq!(
        ok(&mut s, "anim.stop", json!({"entity": "Player"})),
        json!({"entity": PLAYER, "clip": null, "state": "idle", "over_s": null})
    );
    // A fade-out of 0 ends it on the next tick.
    ok(
        &mut s,
        "anim.play",
        json!({"entity": "Player", "clip": "nod", "duration_s": 5.0, "blend_in_s": 0.0,
               "blend_out_s": 0.0}),
    );
    let stopped = ok(&mut s, "anim.stop", json!({"entity": "Player"}));
    assert_eq!(stopped["over_s"], 0.0, "{stopped}");
    let step = ok(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(step["events"][0]["reason"], "stopped", "{step}");
    // A length of 0 is a pose: it plays until it is stopped, and gives no event by itself.
    let r = ok(
        &mut s,
        "anim.play",
        json!({"entity": "Player", "clip": "pose_stand", "duration_s": 0.0}),
    );
    assert!(r["ends_at_s"].is_null() && r["duration_s"].is_null(), "{r}");
    let step = ok(&mut s, "sim.step", json!({"seconds": 5.0}));
    assert!(
        !step["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["event"] == "clip_ended"),
        "{step}"
    );
}

#[test]
fn a_clip_played_again_replaces_the_one_playing() {
    let mut s = field();
    ok(&mut s, "sim.start", json!({}));
    ok(
        &mut s,
        "anim.play",
        json!({"entity": "Player", "clip": "wave", "duration_s": 10.0}),
    );
    ok(&mut s, "sim.step", json!({"ticks": 30}));
    let r = ok(
        &mut s,
        "anim.play",
        json!({"entity": PLAYER, "clip": "cheer", "duration_s": 10.0}),
    );
    assert_eq!(r["replaced"], json!({"clip": "wave"}), "{r}");
    assert!(
        near(r["time_s"].as_f64().unwrap(), 0.0),
        "the new one starts over: {r}"
    );
    let listed = ok(&mut s, "anim.playing", json!({}));
    assert_eq!(listed["playing"].as_array().unwrap().len(), 1, "{listed}");
    assert_eq!(listed["playing"][0]["clip"], "cheer");
    // The replaced one said it ended, at once (no fade: the new one fades in).
    let events = ok(&mut s, "sim.step", json!({"ticks": 1}))["events"]
        .as_array()
        .unwrap()
        .clone();
    assert!(
        events.iter().any(|e| e["event"] == "clip_ended"
            && e["clip"] == "wave"
            && e["reason"] == "replaced"),
        "{events:?}"
    );
    assert!(
        !events.iter().any(|e| e["clip"] == "cheer"),
        "the new one plays on: {events:?}"
    );
}

#[test]
fn the_clips_a_host_hands_over_time_a_play_check_its_name_and_say_what_loops() {
    let mut s = field();
    s.set_model_clips(mannequin_clips());
    // Without a length, and no clips of the model: it plays until it is stopped.
    ok(&mut s, "sim.start", json!({}));
    s.set_model_clips(
        [("other.glb".to_string(), Vec::new())]
            .into_iter()
            .collect(),
    );
    let r = ok(
        &mut s,
        "anim.play",
        json!({"entity": "Player", "clip": "anything"}),
    );
    assert!(r["duration_s"].is_null() && r["ends_at_s"].is_null(), "{r}");
    assert_eq!(r["loop"], false);
    ok(&mut s, "anim.stop", json!({"entity": "Player"}));
    ok(&mut s, "sim.step", json!({"ticks": 12}));
    // With the clips handed over on the running world: the name is checked, the nearest named.
    s.set_model_clips(mannequin_clips());
    let error = err(
        &mut s,
        "anim.play",
        json!({"entity": "Player", "clip": "wav"}),
    );
    assert!(error.contains("`clip` \"wav\""), "{error}");
    assert!(
        error.contains("no clip named \"wav\"; the nearest is \"wave\""),
        "{error}"
    );
    assert!(
        error.contains("its clips are: wave, walk") && error.contains("mannequin.glb"),
        "{error}"
    );
    let error = err(
        &mut s,
        "anim.play",
        json!({"entity": "Player", "clip": "wave", "layer": "uppr_body"}),
    );
    assert!(error.contains("`layer`"), "{error}");
    assert!(error.contains("the nearest is \"upper_body\""), "{error}");
    // The catalogue's length and make are the defaults; the command's numbers win.
    let r = ok(
        &mut s,
        "anim.play",
        json!({"entity": "Player", "clip": "wave"}),
    );
    assert_eq!(r["duration_s"], 2.0, "{r}");
    assert_eq!(r["loop"], false, "made to play once: {r}");
    assert_eq!(r["layer"], "upper_body", "the default layer: {r}");
    let r = ok(
        &mut s,
        "anim.play",
        json!({"entity": "Player", "clip": "walk"}),
    );
    assert_eq!(r["loop"], true, "made to loop: {r}");
    assert!(r["ends_at_s"].is_null(), "{r}");
    let r = ok(
        &mut s,
        "anim.play",
        json!({"entity": "Player", "clip": "walk", "loop": false, "duration_s": 0.5,
               "layer": "channels"}),
    );
    assert_eq!(r["loop"], false, "{r}");
    assert_eq!(r["duration_s"], 0.5, "{r}");
    assert_eq!(r["layer"], "channels");
    // A model whose list of clips is empty refuses any name.
    s.set_model_clips(
        [("characters/mannequin.glb".to_string(), Vec::new())]
            .into_iter()
            .collect(),
    );
    let error = err(
        &mut s,
        "anim.play",
        json!({"entity": "Player", "clip": "wave"}),
    );
    assert!(
        error
            .contains("`characters/mannequin.glb` has no clip named \"wave\"; its clips are: none"),
        "{error}"
    );
    assert_eq!(
        play_of(&mut s)["clip"],
        "walk",
        "the refused command changed nothing"
    );
}

#[test]
fn bad_parameters_name_the_parameter() {
    let mut s = field();
    ok(&mut s, "sim.start", json!({}));
    for (params, said) in [
        (json!({"clip": "wave"}), "missing `entity`"),
        (json!({"entity": "Player"}), "missing `clip`"),
        (json!({"entity": "Player", "clip": "  "}), "`clip` is empty"),
        (
            json!({"entity": "Player", "clip": "wave", "blend_in_s": -1.0}),
            "`blend_in_s`",
        ),
        (
            json!({"entity": "Player", "clip": "wave", "blend_out_s": 11.0}),
            "`blend_out_s`",
        ),
        (
            json!({"entity": "Player", "clip": "wave", "duration_s": -2.0}),
            "`duration_s`",
        ),
        (json!({"entity": "Nobody", "clip": "wave"}), "Nobody"),
        (
            json!({"entity": "Crate", "clip": "wave"}),
            "not a character",
        ),
        (
            json!({"entity": "Player", "clip": "wave", "layer": "head"}),
            "`layer`",
        ),
        (
            json!({"entity": "Player", "clip": "wave", "loop": "yes"}),
            "loop",
        ),
        (
            json!({"entity": "Player", "clip": "wave", "unknown": 1}),
            "unknown",
        ),
    ] {
        let error = err(&mut s, "anim.play", params.clone());
        assert!(error.contains(said), "{params}: {error}");
    }
    assert_eq!(
        ok(&mut s, "anim.playing", json!({})),
        json!({"playing": []}),
        "nothing of the refused commands plays"
    );
    let error = err(&mut s, "anim.stop", json!({"entity": "Crate"}));
    assert!(error.contains("not a character"), "{error}");
    let error = err(&mut s, "anim.stop", json!({}));
    assert!(error.contains("missing `entity`"), "{error}");
    let error = err(&mut s, "anim.playing", json!({"entity": "Nobody"}));
    assert!(error.contains("Nobody"), "{error}");
    let error = err(&mut s, "anim.stop", json!({"entity": "Nobody"}));
    assert!(
        error.contains("`entity`") && error.contains("Nobody"),
        "{error}"
    );
}

#[test]
fn a_clip_that_ends_fires_a_trigger_and_a_trigger_or_script_plays_one() {
    let mut s = field();
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Bystander", "at": [3, 20], "components": [
            {"type": "character"},
            {"type": "model", "asset": "characters/mannequin.glb"}]}),
    );
    s.set_model_clips(mannequin_clips());
    // When the wave comes to its end, a trigger counts (only that end: not a stop, not a
    // replacement) ...
    ok(
        &mut s,
        "trigger.add",
        json!({"id": "wave-over", "when": {"event": "clip_ended", "who": "tag:player",
            "clip": "wave", "reason": "ended"},
            "do": [{"command": "var.set", "params": {"name": "waved", "add": 1}}]}),
    );
    // ... and a script plays the next clip with `$who`, the event's character.
    ok(
        &mut s,
        "script.add",
        json!({"id": "then-cheer", "when": {"event": "clip_ended", "who": "Player", "clip": "wave"},
            "source": r#"emit("anim.play", #{entity: $who, clip: "cheer", duration_s: 1.0}); emit("var.set", #{name: "cheered", add: 1});"#}),
    );
    // A trigger waits for a play of the bystander that was replaced, and stops what replaced
    // it: only that end (not `ended`) and only that character.
    ok(
        &mut s,
        "trigger.add",
        json!({"id": "calm-down", "when": {"event": "clip_ended", "who": "Bystander", "reason": "replaced"},
            "do": [{"command": "anim.stop", "params": {"entity": "$who"}}]}),
    );
    // A bad reason is refused.
    let error = err(
        &mut s,
        "trigger.add",
        json!({"id": "bad", "when": {"event": "clip_ended", "who": "Player", "reason": "finnished"},
            "do": [{"command": "var.set", "params": {"name": "x", "value": 1}}]}),
    );
    assert!(
        error.contains("reason") && error.contains("`ended`, `stopped`, `replaced`"),
        "{error}"
    );
    // A script plays a clip by itself: half a second in, a periodic script has the bystander
    // walk (its make: a loop).
    ok(&mut s, "var.set", json!({"name": "walked", "value": false}));
    ok(
        &mut s,
        "script.add",
        json!({"id": "hum", "when": {"event": "tick", "period_ticks": 30},
            "source": r#"if !variable("walked") { emit("anim.play", #{entity: "Bystander", clip: "walk"}); emit("var.set", #{name: "walked", value: true}); }"#}),
    );
    ok(&mut s, "sim.start", json!({}));
    ok(
        &mut s,
        "anim.play",
        json!({"entity": "Player", "clip": "wave"}),
    );
    let step = ok(&mut s, "sim.step", json!({"ticks": 30}));
    assert_eq!(
        without_ticks(&step),
        json!([{"tick": 30, "event": "var", "name": "walked"}]),
        "{step}"
    );
    let listed = ok(&mut s, "anim.playing", json!({}));
    let clips: Vec<&str> = listed["playing"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["clip"].as_str().unwrap())
        .collect();
    assert_eq!(
        clips,
        ["wave", "walk"],
        "the player and the bystander: {listed}"
    );
    // The wave comes to its end at 2 s.
    let step = ok(&mut s, "sim.step", json!({"seconds": 1.5}));
    assert!(
        step["fired"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["ok"] == true),
        "every trigger and script succeeded: {step}"
    );
    assert_eq!(
        without_ticks(&step),
        json!([
            {"tick": 120, "event": "clip_ended", "who": PLAYER, "clip": "wave", "reason": "ended"},
            {"tick": 120, "event": "var", "name": "waved"},
            {"tick": 120, "event": "var", "name": "cheered"}
        ]),
        "{step}"
    );
    let world = s.current_world();
    assert_eq!(world.vars["waved"], VarValue::Number(1.0), "the wave ended");
    assert_eq!(
        world.vars["cheered"],
        VarValue::Number(1.0),
        "the script played the cheer"
    );
    let p = play_of(&mut s);
    assert_eq!(p["clip"], "cheer", "the script played the next clip");
    assert!(near(p["time_s"].as_f64().unwrap(), 0.0), "{p}");
    // The cheer ends too; the triggers for the wave and for a replacement do not fire.
    let step = ok(&mut s, "sim.step", json!({"seconds": 1.0}));
    let ends: Vec<Value> = step["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == "clip_ended")
        .cloned()
        .collect();
    assert_eq!(
        serde_json::to_value(&ends).unwrap(),
        json!([
            {"tick": 180, "event": "clip_ended", "who": PLAYER, "clip": "cheer", "reason": "ended"}
        ]),
        "{step}"
    );
    assert!(
        !step["fired"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["trigger"] == "calm-down")
    );
    assert_eq!(s.current_world().vars["waved"], VarValue::Number(1.0));
    assert_eq!(s.current_world().vars["cheered"], VarValue::Number(1.0));
    // The bystander still walks (a loop); stopped by hand, it leaves.
    let stopped = ok(&mut s, "anim.stop", json!({"entity": "Bystander"}));
    assert_eq!(stopped["state"], "stopping", "{stopped}");
    // A replaced play says so, and the trigger for that fires.
    ok(&mut s, "sim.step", json!({"ticks": 12}));
    ok(
        &mut s,
        "anim.play",
        json!({"entity": "Bystander", "clip": "cheer"}),
    );
    ok(
        &mut s,
        "anim.play",
        json!({"entity": "Bystander", "clip": "wave"}),
    );
    let step = ok(&mut s, "sim.step", json!({"ticks": 1}));
    assert_eq!(
        without_ticks(&step),
        json!([{"tick": 192, "event": "clip_ended", "who": 3, "clip": "cheer", "reason": "replaced"}]),
        "{step}"
    );
    assert!(
        step["fired"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["trigger"] == "calm-down" && f["ok"] == true),
        "{step}"
    );
    // The trigger stopped the bystander's wave: it is on its way out; the player plays on.
    let listed = ok(&mut s, "anim.playing", json!({"entity": "Bystander"}));
    assert_eq!(listed["playing"][0]["clip"], "wave", "{listed}");
    assert_eq!(listed["playing"][0]["phase"], "fading_out", "{listed}");
    assert_eq!(
        ok(&mut s, "anim.playing", json!({"entity": PLAYER})),
        json!({"playing": []}),
        "the player's cheer ended at 3 s: {listed}"
    );
    // The wave of the bystander leaves as `stopped`: the trigger and the script of the wave,
    // which wait for the player's to `end`, do not fire.
    let step = ok(&mut s, "sim.step", json!({"seconds": 0.5}));
    assert_eq!(
        without_ticks(&step),
        // Stopped by the trigger in the step that handed out the event: from tick 193, so
        // gone at 205.
        json!([{"tick": 205, "event": "clip_ended", "who": 3, "clip": "wave", "reason": "stopped"}]),
        "{step}"
    );
    assert_eq!(s.current_world().vars["waved"], VarValue::Number(1.0));
    assert_eq!(s.current_world().vars["cheered"], VarValue::Number(1.0));
}

#[test]
fn a_character_that_goes_down_stops_playing_and_a_removed_one_is_forgotten() {
    let mut s = field();
    ok(&mut s, "sim.start", json!({}));
    ok(
        &mut s,
        "anim.play",
        json!({"entity": "Player", "clip": "dance", "loop": true}),
    );
    // Its health used up on the running world: it is down from the next step on.
    ok(
        &mut s,
        "entity.set_component",
        json!({"id": "Player", "component": {"type": "health", "current": 0, "max": 100}}),
    );
    let step = ok(&mut s, "sim.step", json!({"ticks": 1}));
    assert!(
        step["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["event"] == "clip_ended"
                && e["clip"] == "dance"
                && e["reason"] == "stopped"),
        "{step}"
    );
    assert_eq!(
        ok(&mut s, "anim.playing", json!({})),
        json!({"playing": []})
    );
    // Down, the character plays nothing new.
    let error = err(
        &mut s,
        "anim.play",
        json!({"entity": "Player", "clip": "wave"}),
    );
    assert!(error.contains("down"), "{error}");
    // A character removed while it plays is forgotten, without an event.
    let dancer = ok(
        &mut s,
        "entity.add",
        json!({"name": "Dancer", "at": [2, 20], "components": [{"type": "character"}]}),
    )["id"]
        .as_u64()
        .unwrap();
    assert_ne!(dancer, PLAYER);
    ok(
        &mut s,
        "anim.play",
        json!({"entity": dancer, "clip": "dance", "loop": true}),
    );
    ok(&mut s, "entity.remove", json!({"id": dancer}));
    // That it was placed is the only thing said of it.
    let step = ok(&mut s, "sim.step", json!({"ticks": 1}));
    let events = step["events"].as_array().unwrap();
    assert_eq!(events.len(), 1, "{step}");
    assert_eq!(events[0]["event"], "spawned", "{step}");
    assert_eq!(events[0]["target"], json!(dancer), "{step}");
    assert_eq!(
        ok(&mut s, "anim.playing", json!({})),
        json!({"playing": []})
    );
}

/// The same for a character that falls (`docs/design/death.md`, *The picture*, the fourth
/// rule): while the simulation has a record of its fall, `anim.play` is refused, and a play
/// that runs when it goes down ends in that tick. One clip of one body: the picture draws the
/// fall, and no second clip over it.
#[test]
fn a_character_that_falls_plays_no_clip_while_the_record_of_its_fall_is_there() {
    let mut s = field();
    // A character of the engine's own: it falls when it goes down; and health to lose.
    ok(
        &mut s,
        "entity.set_component",
        json!({"id": "Player", "component": {"type": "character", "collapse": {}}}),
    );
    ok(
        &mut s,
        "entity.set_component",
        json!({"id": "Player", "component": {"type": "health", "current": 100, "max": 100}}),
    );
    // A launcher right by it that downs it with one round.
    let gun = ok(
        &mut s,
        "entity.add",
        json!({"name": "Gun", "at": [0.36, 20], "components": [
            {"type": "launcher", "muzzle_velocity_mps": 922, "mass_kg": 0.00402,
             "damage_per_joule": 1.0, "muzzle_height_m": 1.1, "sound_range_m": 0}]}),
    )["id"]
        .as_u64()
        .unwrap();
    ok(&mut s, "sim.start", json!({}));
    ok(
        &mut s,
        "anim.play",
        json!({"entity": "Player", "clip": "dance", "loop": true}),
    );
    ok(&mut s, "sim.step", json!({"ticks": 1}));
    ok(
        &mut s,
        "sim.fire",
        json!({"entity": gun, "yaw_deg": 90.0, "pitch_deg": 0.0}),
    );
    let step = ok(&mut s, "sim.step", json!({"ticks": 1}));
    let events = step["events"].as_array().unwrap();
    assert!(
        events.iter().any(|e| e["event"] == "clip_ended"
            && e["clip"] == "dance"
            && e["reason"] == "stopped"),
        "the play ends in the tick it goes down: {step}"
    );
    assert_eq!(
        ok(&mut s, "anim.playing", json!({})),
        json!({"playing": []})
    );
    // The record of the fall is there, and the refusal names the state.
    let fallen = ok(&mut s, "collapse.inspect", json!({"entity": "Player"}));
    assert!(
        fallen.get("fallen").is_some_and(|f| f.is_object()),
        "a record of the fall: {fallen}"
    );
    let error = err(
        &mut s,
        "anim.play",
        json!({"entity": "Player", "clip": "wave"}),
    );
    assert!(error.contains("down"), "{error}");
    // It stays refused while the body lies, and the record stays.
    ok(&mut s, "sim.step", json!({"ticks": 120}));
    let error = err(
        &mut s,
        "anim.play",
        json!({"entity": "Player", "clip": "wave"}),
    );
    assert!(error.contains("down"), "{error}");
}

#[test]
fn played_clips_are_journaled_and_the_same_commands_hash_alike() {
    let mut s = field();
    ok(&mut s, "sim.start", json!({}));
    ok(
        &mut s,
        "anim.play",
        json!({"entity": "Player", "clip": "wave", "duration_s": 1.0}),
    );
    // While it plays the hash is not the hash of a world where nobody plays.
    // The same run without the clip, to the same tick: 30 + 60 ticks.
    let quiet = {
        let mut q = field();
        ok(&mut q, "sim.start", json!({}));
        ok(&mut q, "sim.step", json!({"ticks": 90}));
        ok(&mut q, "sim.state", json!({}))["hash"].clone()
    };
    ok(&mut s, "sim.step", json!({"ticks": 30}));
    let playing_hash = ok(&mut s, "sim.state", json!({}))["hash"].clone();
    assert_ne!(playing_hash, quiet, "what plays is in the hash");
    ok(&mut s, "anim.stop", json!({"entity": "Player"}));
    ok(&mut s, "sim.step", json!({"seconds": 1.0}));
    let hash = ok(&mut s, "sim.state", json!({}))["hash"].clone();
    assert_eq!(
        hash, quiet,
        "once nothing plays, the hash is the quiet one again"
    );
    let journal = s.journal().unwrap();
    let commands: Vec<&str> = journal.entries.iter().map(|e| e.command.as_str()).collect();
    assert_eq!(
        commands,
        ["anim.play", "sim.step", "anim.stop", "sim.step"],
        "the play commands are recorded with their ticks"
    );
    let replay = journal.replay(None).unwrap();
    assert!(replay.divergence.is_none(), "{:?}", replay.divergence);
    assert_eq!(replay.hash, hash);
    // The same commands on a second session give the same hash at every step.
    let mut again = field();
    again.run("sim.start", &json!({})).unwrap();
    for entry in &journal.entries {
        let h = again.run(&entry.command, &entry.params).unwrap();
        let _ = h;
    }
    assert_eq!(again.run("sim.state", &json!({})).unwrap()["hash"], hash);
    // A play that was cut short, and one that went on, hash apart while they exist.
    let (mut a, mut b) = (field(), field());
    for t in [&mut a, &mut b] {
        ok(t, "sim.start", json!({}));
        ok(
            t,
            "anim.play",
            json!({"entity": "Player", "clip": "wave", "duration_s": 2.0, "loop": true}),
        );
    }
    ok(
        &mut b,
        "anim.play",
        json!({"entity": "Player", "clip": "nod", "duration_s": 2.0, "loop": true}),
    );
    ok(&mut a, "sim.step", json!({"ticks": 7}));
    ok(&mut b, "sim.step", json!({"ticks": 7}));
    assert_ne!(
        ok(&mut a, "sim.state", json!({}))["hash"],
        ok(&mut b, "sim.state", json!({}))["hash"],
        "another clip on the same character hashes apart"
    );
}
