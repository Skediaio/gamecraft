//! Sound as commands (`docs/design/sound.md`): `sound.set` on the document and on a running
//! world (giving, changing and taking away the settings), `sound.audible` at a point of a
//! running world, a mount's `silences_db`, a journal of a world that hears by level
//! replaying to the same hash, and the host's ear (`sim.listen`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{example, example_with_mounts, refuse};
use gamecraft_engine::Session;
use gamecraft_world::Sound;
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn defaults() -> Value {
    json!({
        "threshold_db": 40.0,
        "air_db_per_km": 10.0,
        "solid_db": 6.0,
        "footstep": {
            "stride_m": 0.75,
            "walk_db": 60.0,
            "run_db": 75.0,
            "crouch_db": 50.0,
            "prone_db": 45.0,
        },
        "impact_db": 85.0,
        "flyby_m": 10.0,
    })
}

#[test]
fn sound_set_turns_the_defaults_on_and_changes_what_is_given() {
    let mut s = example();
    assert_eq!(
        run(&mut s, "world.inspect", json!({}))["sound"],
        json!(null)
    );
    assert!(s.document().sound.is_none());
    let r = run(&mut s, "sound.set", json!({}));
    assert_eq!(r, json!({"sound": defaults()}), "{r}");
    assert_eq!(s.document().sound, Some(Sound::default()));
    let text = s.document().to_json().unwrap();
    assert!(text.contains("\"sound\": {}"), "{text}");
    assert_eq!(run(&mut s, "world.inspect", json!({}))["sound"], defaults());
    // Only the fields given change.
    let r = run(
        &mut s,
        "sound.set",
        json!({"threshold_db": 45, "solid_db": 12, "stride_m": 0.9}),
    );
    let mut expected = defaults();
    expected["threshold_db"] = json!(45.0);
    expected["solid_db"] = json!(12.0);
    expected["footstep"]["stride_m"] = json!(0.9);
    assert_eq!(r["sound"], expected, "{r}");
    assert_eq!(
        s.document().sound.as_ref().map(|x| x.threshold_db),
        Some(45.0)
    );
    // Enabled again with nothing given: the defaults where a world had none, kept otherwise.
    run(&mut s, "sound.set", json!({"enabled": false}));
    assert_eq!(s.document().sound, None);
    run(&mut s, "sound.set", json!({"enabled": true}));
    assert_eq!(s.document().sound, Some(Sound::default()));
    // Four undo steps, each command one, back through the states in reverse.
    assert_eq!(common::undo_depth(&s), 4);
    s.undo().unwrap();
    assert_eq!(s.document().sound, None, "enabled false");
    s.undo().unwrap();
    assert_eq!(
        s.document()
            .sound
            .as_ref()
            .map(|x| (x.threshold_db, x.solid_db, x.footstep.stride_m)),
        Some((45.0, 12.0, 0.9))
    );
    s.undo().unwrap();
    assert_eq!(s.document().sound, Some(Sound::default()));
    s.undo().unwrap();
    assert_eq!(s.document().sound, None);
}

#[test]
fn sound_set_refuses_what_is_out_of_range_naming_the_field() {
    let mut s = example();
    for (params, field) in [
        (json!({"threshold_db": -1}), "sound.threshold_db"),
        (json!({"air_db_per_km": 100000}), "sound.air_db_per_km"),
        (json!({"solid_db": -6}), "sound.solid_db"),
        (json!({"impact_db": 300}), "sound.impact_db"),
        (json!({"flyby_m": 1001}), "sound.flyby_m"),
        (json!({"stride_m": 0}), "sound.stride_m"),
        (json!({"stride_m": 11}), "sound.stride_m"),
        (json!({"walk_db": -1}), "sound.walk_db"),
        (json!({"run_db": 201}), "sound.run_db"),
        (json!({"crouch_db": 1000}), "sound.crouch_db"),
        (json!({"prone_db": -5}), "sound.prone_db"),
    ] {
        refuse(&mut s, "sound.set", params.clone(), &[field]);
    }
    refuse(
        &mut s,
        "sound.set",
        json!({"threshold_db": "loud"}),
        &["threshold_db"],
    );
    refuse(&mut s, "sound.set", json!({"loudness": 3}), &["loudness"]);
    // A world that is not valid for another reason is refused as before: nothing to do
    // with sound.
    assert!(s.document().sound.is_none());
}

#[test]
fn sound_set_disabled_takes_the_settings_away() {
    let mut s = example();
    run(&mut s, "sound.set", json!({"threshold_db": 45}));
    // With the switch off, the fields given are refused: there would be nothing to change.
    refuse(
        &mut s,
        "sound.set",
        json!({"enabled": false, "threshold_db": 50}),
        &["enabled"],
    );
    let r = run(&mut s, "sound.set", json!({"enabled": false}));
    assert_eq!(r, json!({"sound": null}));
    assert_eq!(s.document().sound, None);
    assert_eq!(
        run(&mut s, "world.inspect", json!({}))["sound"],
        json!(null)
    );
    assert!(!s.document().to_json().unwrap().contains("\"sound\""));
    assert_eq!(common::undo_depth(&s), 2);
    s.undo().unwrap();
    assert_eq!(
        s.document().sound.as_ref().map(|x| x.threshold_db),
        Some(45.0)
    );
}

/// A flat range of 16 km with `sound` settings, a gun at the origin, a listener 100 m north
/// and one at 6 km: playing.
fn sounding() -> Session {
    let mut s = Session::new(gamecraft_world::World::new("range", 5));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 16384, "cell_m": 64}),
    );
    run(&mut s, "sound.set", json!({}));
    run(
        &mut s,
        "entity.add",
        json!({"name": "Gun", "at": [0, 0], "components": [
            {"type": "launcher", "sound_db": 160, "rate_s": 0.05, "max_flight_s": 0.01}
        ]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Near", "at": [0, -100], "components": [{"type": "character"}]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Far", "at": [0, -6000], "components": [{"type": "character"}]}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    s
}

/// The id of the entity named `name` of the document of `s`.
fn named(s: &Session, name: &str) -> Value {
    let world = s.document();
    let id = world
        .entities()
        .find(|e| e.name == name)
        .unwrap_or_else(|| panic!("no entity named {name}"))
        .id
        .0;
    json!(id)
}

#[test]
fn sound_audible_lists_what_a_point_hears() {
    let mut s = sounding();
    let at = json!([0.0, 1.65, -100.0]);
    let r = run(&mut s, "sound.audible", json!({"at": at}));
    assert_eq!(r["sounds"], json!([]), "nothing has sounded yet");
    assert_eq!(r["threshold_db"], json!(40.0));
    assert_eq!(r["at"], at);
    assert_eq!(r["tick"], json!(1));
    run(
        &mut s,
        "sim.fire",
        json!({"entity": "Gun", "yaw_deg": 90, "pitch_deg": 80}),
    );
    let gun = named(&s, "Gun");
    let r = run(&mut s, "sound.audible", json!({"at": at}));
    let sounds = r["sounds"].as_array().unwrap();
    assert_eq!(sounds.len(), 1, "{r}");
    let s0 = &sounds[0];
    assert_eq!(s0["kind"], json!("shot"));
    assert_eq!(s0["source"], gun, "the shooter caused it");
    assert_eq!(s0["point"], json!([0.0, 1.5, 0.0]));
    assert_eq!(s0["tick"], json!(1));
    assert_eq!(s0["solids"], json!(0));
    assert_eq!(s0["distance_m"], json!(100.0));
    assert_eq!(
        s0["direction_deg"],
        json!(180.0),
        "the gun is south of the point"
    );
    assert_eq!(s0["level_db"], json!(119.0), "{}", s0["level_db"]);
    // Within 50 m of the point: nothing. Within 101: it.
    let r = run(&mut s, "sound.audible", json!({"at": at, "radius": 50}));
    assert_eq!(r["sounds"], json!([]));
    let r = run(&mut s, "sound.audible", json!({"at": at, "radius": 101}));
    assert_eq!(r["sounds"].as_array().unwrap().len(), 1);
    // A second later it is out of the list.
    run(&mut s, "sim.step", json!({"ticks": 60}));
    let r = run(&mut s, "sound.audible", json!({"at": at}));
    assert_eq!(r["sounds"], json!([]));
    // The same rule the characters hear by: the step answers' `heard` events, once the
    // blast has travelled the 100 m (0.29 s: the 18th tick after the shot).
    let near = named(&s, "Near");
    let far = named(&s, "Far");
    run(
        &mut s,
        "sim.fire",
        json!({"entity": "Gun", "yaw_deg": 90, "pitch_deg": 80}),
    );
    let shot_tick = s.live().unwrap().tick();
    let heard = hear(&mut s, 20);
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!(heard[0]["who"], near);
    assert_eq!(heard[0]["target"], gun);
    assert_eq!(heard[0]["kind"], json!("blast"));
    assert!((heard[0]["level_db"].as_f64().unwrap() - 119.0).abs() < 0.01);
    assert_eq!(heard[0]["distance_band"], json!("middle"));
    assert_eq!(heard[0]["arrive_tick"], json!(shot_tick + 18));
    assert_eq!(heard[0]["tick"], json!(shot_tick + 18));
    assert!(
        !heard.iter().any(|e| e["who"] == far),
        "the one at 6 km does not hear it"
    );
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

#[test]
fn sound_audible_says_why_nothing_can_be_listed() {
    let mut s = example();
    let r = run(&mut s, "sound.audible", json!({"at": [0, 1.65, 0]}));
    assert_eq!(r["sounds"], json!([]));
    assert_eq!(r["tick"], json!(null));
    assert_eq!(r["threshold_db"], json!(null));
    assert!(r["why"].as_str().unwrap().contains("sim.start"), "{r}");
    run(&mut s, "sim.start", json!({}));
    let r = run(&mut s, "sound.audible", json!({"at": [0, 1.65, 0]}));
    assert_eq!(r["tick"], json!(0));
    assert!(r["why"].as_str().unwrap().contains("sound.set"), "{r}");
    assert!(r.get("why").is_some_and(|w| !w.is_null()));
    run(&mut s, "sound.set", json!({}));
    let r = run(&mut s, "sound.audible", json!({"at": [0, 1.65, 0]}));
    assert!(
        r.get("why").is_none(),
        "nothing has sounded, and that is all: {r}"
    );
    assert_eq!(r["threshold_db"], json!(40.0));
    refuse(
        &mut s,
        "sound.audible",
        json!({"at": [0, 1.65, 0], "radius": -1}),
        &["radius"],
    );
    refuse(&mut s, "sound.audible", json!({"at": [0, 1.65]}), &["at"]);
    refuse(&mut s, "sound.audible", json!({}), &["at"]);
}

#[test]
fn sound_settings_change_a_running_world_at_once() {
    let mut s = Session::new(gamecraft_world::World::new("range", 5));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 1024}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Gun", "at": [0, 0], "components": [
            {"type": "launcher", "sound_range_m": 50, "rate_s": 0.05, "max_flight_s": 0.01}
        ]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Far", "at": [0, -400], "components": [{"type": "character"}]}),
    );
    run(&mut s, "sim.start", json!({}));
    let gun = named(&s, "Gun");
    let far = named(&s, "Far");
    run(&mut s, "sim.step", json!({"ticks": 3}));
    // By range: 400 m is beyond the launcher's 50 m.
    run(
        &mut s,
        "sim.fire",
        json!({"entity": "Gun", "yaw_deg": 90, "pitch_deg": 80}),
    );
    let r = run(&mut s, "sim.step", json!({"ticks": 3}));
    assert!(
        r["events"].as_array().unwrap().is_empty(),
        "{}",
        r["events"]
    );
    // By level, from the command on: the default 160 dB at 1 m is heard at 400 m, as its
    // blast, 1.17 s after the shot.
    run(&mut s, "sound.set", json!({}));
    assert!(s.live().unwrap().world().sound.is_some());
    run(
        &mut s,
        "sim.fire",
        json!({"entity": "Gun", "yaw_deg": 90, "pitch_deg": 80}),
    );
    let heard = hear(&mut s, 80);
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!(heard[0]["who"], far);
    assert_eq!(heard[0]["target"], gun);
    assert_eq!(heard[0]["kind"], json!("blast"));
    assert_eq!(
        heard[0]["distance_band"],
        json!("middle"),
        "400 m is within 500"
    );
    // Back to the rule of the range.
    run(&mut s, "sound.set", json!({"enabled": false}));
    run(
        &mut s,
        "sim.fire",
        json!({"entity": "Gun", "yaw_deg": 90, "pitch_deg": 80}),
    );
    let r = run(&mut s, "sim.step", json!({"ticks": 3}));
    assert!(
        r["events"].as_array().unwrap().is_empty(),
        "{}",
        r["events"]
    );
}

#[test]
fn a_mount_silences_a_shot_of_its_entity() {
    let mut s = example_with_mounts();
    let r = run(
        &mut s,
        "attachment.add",
        json!({"entity": "Rifle", "socket": "rail_left", "asset": "models/suppressor.glb", "silences_db": 25}),
    );
    assert_eq!(r["silences_db"], json!(25.0), "{r}");
    let list = run(&mut s, "attachment.list", json!({"entity": "Rifle"}));
    let rifle = &list["entities"][0];
    let mount = rifle["attachments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["socket"] == "rail_left")
        .unwrap();
    assert_eq!(mount["silences_db"], json!(25.0));
    // The sight silences nothing: the field is left out.
    let sight = rifle["attachments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["socket"] == "rail_top")
        .unwrap();
    assert!(sight.get("silences_db").is_none(), "{sight}");
    // Swapped: the new model keeps the silencing unless one is given.
    let r = run(
        &mut s,
        "attachment.set",
        json!({"entity": "Rifle", "path": ["rail_left"], "asset": "models/torch.glb", "silences_db": 30}),
    );
    assert_eq!(r["silences_db"], json!(30.0), "{r}");
    let world = s.document();
    let text = world.to_json().unwrap();
    assert!(text.contains("\"silences_db\": 30.0"), "{text}");
    let model = world
        .entities()
        .find(|e| e.name == "Rifle")
        .unwrap()
        .model()
        .unwrap();
    let silences: Vec<Option<f64>> = model.attachments.iter().map(|a| a.silences_db).collect();
    assert_eq!(
        silences,
        vec![None, Some(30.0)],
        "in the order of the mounts: the sight on rail_top, the torch on rail_left"
    );
    refuse(
        &mut s,
        "attachment.add",
        json!({"entity": "Rifle", "socket": "rail_left", "asset": "models/suppressor.glb", "silences_db": 70}),
        &["silences_db"],
    );
    refuse(
        &mut s,
        "attachment.set",
        json!({"entity": "Rifle", "path": ["rail_left"], "asset": "models/torch.glb", "silences_db": -1}),
        &["silences_db"],
    );
}

#[test]
fn a_journal_of_a_world_that_hears_by_level_replays_to_the_same_hash() {
    let mut s = sounding();
    run(
        &mut s,
        "entity.add",
        json!({"name": "Runner", "at": [3, 0], "components": [{"type": "character"}]}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Runner", "forward": 1, "run": true, "yaw_deg": 270}),
    );
    run(&mut s, "sim.step", json!({"seconds": 1.5}));
    run(
        &mut s,
        "sim.fire",
        json!({"entity": "Gun", "yaw_deg": 90, "pitch_deg": 80}),
    );
    run(&mut s, "sim.step", json!({"seconds": 1.5}));
    run(&mut s, "sound.set", json!({"threshold_db": 50}));
    run(&mut s, "sim.step", json!({"seconds": 1.0}));
    run(
        &mut s,
        "sim.fire",
        json!({"entity": "Gun", "yaw_deg": 90, "pitch_deg": 80}),
    );
    run(&mut s, "sim.step", json!({"ticks": 1}));
    // The runner passed `at` in the last second: its steps and the shot are audible there.
    let r = run(&mut s, "sound.audible", json!({"at": [15, 1.65, 0]}));
    let kinds: Vec<&str> = r["sounds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["kind"].as_str().unwrap())
        .collect();
    assert!(
        kinds.contains(&"shot") && kinds.contains(&"footstep"),
        "{r}"
    );
    let journal = s.journal().unwrap();
    let commands: Vec<&str> = journal.entries.iter().map(|e| e.command.as_str()).collect();
    assert_eq!(
        commands,
        [
            "sim.step",
            "entity.add",
            "sim.step",
            "sim.input",
            "sim.step",
            "sim.fire",
            "sim.step",
            "sound.set",
            "sim.step",
            "sim.fire",
            "sim.step",
        ],
        "the query is not recorded; the settings on the running world are"
    );
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(
        Some(replay.hash.clone()),
        journal.end.clone().map(|e| e.hash)
    );
}

#[test]
fn the_hosts_ear_hears_a_crack_and_a_blast_through_the_commands() {
    let mut s = Session::new(gamecraft_world::World::new("range", 5));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 2048, "cell_m": 32}),
    );
    run(&mut s, "sound.set", json!({}));
    run(
        &mut s,
        "entity.add",
        json!({"name": "Gun", "at": [0, 0], "components": [
            {"type": "launcher", "muzzle_velocity_mps": 900, "ballistic_coefficient": 100000,
             "dispersion_mrad": 0, "diameter_mm": 5.56, "rate_s": 0.05, "max_flight_s": 2}
        ]}),
    );
    // A `heard` trigger without a `who` filter: it waits for a character, never for the ear.
    run(
        &mut s,
        "trigger.add",
        json!({"id": "ears", "when": {"event": "heard"},
                "do": [{"command": "var.set", "params": {"name": "alarm", "value": true}}]}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let gun = named(&s, "Gun");
    // Not a point: refused, naming `at`, and nothing changes.
    refuse(&mut s, "sim.listen", json!({"at": [1, "a", 3]}), &["`at`"]);
    let at = json!([5.0, 1.65, -600.0]);
    let r = run(&mut s, "sim.listen", json!({"at": at}));
    assert_eq!(r, json!({"at": at, "tick": 1}));
    assert_eq!(s.live().unwrap().ear(), Some([5.0, 1.65, -600.0]));
    // The round passes the ear 5 m away, at the height of the eyes.
    run(
        &mut s,
        "sim.fire",
        json!({"entity": "Gun", "yaw_deg": 0, "pitch_deg": 0.2223}),
    );
    let mut fired = Vec::new();
    let mut heard = Vec::new();
    for _ in 0..150 {
        let r = run(&mut s, "sim.step", json!({"ticks": 1}));
        heard.extend(
            r["events"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|e| e["event"] == "heard")
                .cloned(),
        );
        fired.extend(r["fired"].as_array().into_iter().flatten().cloned());
    }
    let kinds: Vec<&str> = heard.iter().map(|e| e["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["crack", "flyby", "blast"], "{heard:?}");
    for e in &heard {
        assert!(e.get("who").is_none(), "the ear is nobody's: {e}");
        assert_eq!(e["target"], gun);
        assert!(e["arrive_tick"].is_u64(), "{e}");
        assert!(e["direction_deg"].is_number(), "{e}");
    }
    let miss = heard[0]["miss_m"].as_f64().unwrap();
    assert!(miss > 4.9 && miss < 5.1, "{miss}");
    assert!(
        heard[0].get("speed_mps").is_none(),
        "a crack says no speed: {}",
        heard[0]
    );
    // The flyby: 5 m of miss, at about 899 m/s, 1 ms after the crack.
    let flyby = &heard[1];
    assert!(
        (flyby["miss_m"].as_f64().unwrap() - miss).abs() < 0.01,
        "{flyby}"
    );
    assert!(
        (flyby["speed_mps"].as_f64().unwrap() - 899.0).abs() < 1.0,
        "{flyby}"
    );
    assert!(flyby["arrive_tick"].as_u64() >= heard[0]["arrive_tick"].as_u64());
    assert!(heard[1].get("distance_band").is_none());
    assert!(heard[2].get("miss_m").is_none());
    assert!(heard[2].get("speed_mps").is_none());
    assert_eq!(heard[2]["distance_band"], json!("far"));
    assert!(fired.is_empty(), "no trigger fires for the ear: {fired:?}");
    // Left out, `at` takes the ear away, as null does.
    let r = run(&mut s, "sim.listen", json!({"at": null}));
    assert_eq!(r, json!({"at": null, "tick": 151}));
    assert_eq!(s.live().unwrap().ear(), None);
    // The host's ear shares the arrival queue, so the journal keeps its moves.
    assert!(
        s.journal()
            .unwrap()
            .entries
            .iter()
            .any(|e| e.command == "sim.listen")
    );
    let before = s.live().unwrap().state_hash();
    run(&mut s, "sim.listen", json!({"at": [0.0, 1.65, 0.0]}));
    assert_eq!(s.live().unwrap().state_hash(), before);
    let save = run(&mut s, "sim.save", json!({}));
    run(&mut s, "sim.load", json!({"save": save}));
    assert_eq!(s.live().unwrap().ear(), Some([0.0, 1.65, 0.0]));
}

#[test]
fn sim_listen_needs_a_simulation() {
    let mut s = example();
    refuse(
        &mut s,
        "sim.listen",
        json!({"at": [0, 1.65, 0]}),
        &["no simulation is running"],
    );
}

#[test]
fn a_flyby_is_heard_within_the_distance_the_settings_name() {
    let mut s = Session::new(gamecraft_world::World::new("range", 5));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 2048, "cell_m": 32}),
    );
    // The distance is the world's to set: here 12 m, and the file keeps it.
    let r = run(&mut s, "sound.set", json!({"flyby_m": 12}));
    assert_eq!(r["sound"]["flyby_m"], json!(12.0));
    assert_eq!(s.document().sound.as_ref().unwrap().flyby_m, 12.0);
    assert!(
        s.document().to_json().unwrap().contains("flyby_m"),
        "written when not the default"
    );
    run(&mut s, "sound.set", json!({"flyby_m": 10}));
    assert!(
        !s.document().to_json().unwrap().contains("flyby_m"),
        "the default is not written"
    );
    run(&mut s, "sound.set", json!({"flyby_m": 12}));
    run(
        &mut s,
        "entity.add",
        json!({"name": "Gun", "at": [0, 0], "components": [
            {"type": "launcher", "muzzle_velocity_mps": 900, "ballistic_coefficient": 100000,
             "dispersion_mrad": 0, "diameter_mm": 5.56, "rate_s": 0.05, "max_flight_s": 2}
        ]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Near", "at": [3, -600], "components": [{"type": "character"}]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Far", "at": [30, -600], "components": [{"type": "character"}]}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    // Raised for the drop over 600 m (2.18 m in 2/3 s) and the 0.15 m from bore to eye.
    run(
        &mut s,
        "sim.fire",
        json!({"entity": "Gun", "yaw_deg": 0, "pitch_deg": 0.2223}),
    );
    let (near, far, gun) = (named(&s, "Near"), named(&s, "Far"), named(&s, "Gun"));
    let heard = hear(&mut s, 150);
    let of = |who: &Value| -> Vec<&Value> { heard.iter().filter(|e| e["who"] == *who).collect() };
    let kinds = |who: &Value| -> Vec<&str> {
        of(who)
            .iter()
            .map(|e| e["kind"].as_str().unwrap())
            .collect()
    };
    // Within 12 m: the crack, the flyby, the blast; the flyby's miss is the closed form's,
    // 3 m, within a centimetre, and it says the round's speed.
    assert_eq!(kinds(&near), ["crack", "flyby", "blast"], "{heard:?}");
    let flyby = of(&near)[1];
    assert!(
        (flyby["miss_m"].as_f64().unwrap() - 3.0).abs() < 0.01,
        "{flyby}"
    );
    assert!(
        (flyby["speed_mps"].as_f64().unwrap() - 899.0).abs() < 1.0,
        "{flyby}"
    );
    assert!(flyby.get("surface").is_none());
    assert!(flyby.get("distance_band").is_none());
    assert_eq!(flyby["target"], gun);
    // At 30 m: no flyby (the crack is within its own 50 m).
    assert_eq!(kinds(&far), ["crack", "blast"], "{heard:?}");
    assert!(of(&gun).is_empty(), "the shooter hears nothing of its own");
    // The window of a `heard` trigger sees it as any `heard` event.
    assert!(heard[1]["arrive_tick"].is_u64());
    // 0 is none, and beyond 1000 m is refused naming the field.
    refuse(
        &mut s,
        "sound.set",
        json!({"flyby_m": -1}),
        &["sound.flyby_m"],
    );
    let r = run(&mut s, "sound.set", json!({"flyby_m": 0}));
    assert_eq!(r["sound"]["flyby_m"], json!(0.0));
}

#[test]
fn sound_audible_at_tick_lists_what_arrives_around_a_tick() {
    // A gun 686 m south of `at`: its shot arrives two seconds later, at the 120th tick
    // after the shot's, to the tick.
    let mut s = Session::new(gamecraft_world::World::new("range", 5));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 16384, "cell_m": 64}),
    );
    run(&mut s, "sound.set", json!({}));
    run(
        &mut s,
        "entity.add",
        json!({"name": "Gun", "at": [0, 0], "components": [
            {"type": "launcher", "sound_db": 160, "rate_s": 0.05, "max_flight_s": 0.01}
        ]}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    let at = json!([0.0, 1.5, 686.0]);
    run(
        &mut s,
        "sim.fire",
        json!({"entity": "Gun", "yaw_deg": 180, "pitch_deg": 80}),
    );
    let shot = s.live().unwrap().tick();
    let gun = named(&s, "Gun");
    // As it starts: listed among the last second's sounds, with when it will arrive.
    let r = run(&mut s, "sound.audible", json!({"at": at}));
    assert_eq!(r["sounds"].as_array().unwrap().len(), 1, "{r}");
    let s0 = &r["sounds"][0];
    assert_eq!(s0["kind"], json!("shot"));
    assert_eq!(s0["arrive_tick"], json!(shot + 120));
    assert_eq!(
        s0["arrive_offset_s"],
        json!(0.0167),
        "the end of the tick, to a tenth of a millisecond"
    );
    assert!(r.get("at_tick").is_none(), "{r}");
    // Around the 120th tick after the shot: it arrives there; two seconds later: nothing.
    let r = run(
        &mut s,
        "sound.audible",
        json!({"at": at, "at_tick": shot + 120}),
    );
    assert_eq!(r["at_tick"], json!(shot + 120));
    assert_eq!(r["from_tick"], json!(shot + 60));
    assert_eq!(r["to_tick"], json!(shot + 180));
    let sounds = r["sounds"].as_array().unwrap();
    assert_eq!(sounds.len(), 1, "{r}");
    assert_eq!(sounds[0]["source"], gun);
    assert_eq!(sounds[0]["arrive_tick"], json!(shot + 120));
    assert_eq!(sounds[0]["tick"], json!(shot));
    let r = run(
        &mut s,
        "sound.audible",
        json!({"at": at, "at_tick": shot + 200}),
    );
    assert_eq!(r["sounds"], json!([]), "{r}");
    // Two seconds on, it is no longer among the last second's starts, but it is still on
    // its way everywhere it can be heard: around the tick it arrived, it is listed.
    run(&mut s, "sim.step", json!({"ticks": 130}));
    let r = run(&mut s, "sound.audible", json!({"at": at}));
    assert_eq!(r["sounds"], json!([]), "{r}");
    let r = run(
        &mut s,
        "sound.audible",
        json!({"at": at, "at_tick": shot + 119}),
    );
    let sounds = r["sounds"].as_array().unwrap();
    assert_eq!(sounds.len(), 1, "{r}");
    assert_eq!(sounds[0]["arrive_tick"], json!(shot + 120));
    // A tick that is not one is refused, naming it; so is one below 0.
    refuse(
        &mut s,
        "sound.audible",
        json!({"at": at, "at_tick": 1.5}),
        &["at_tick"],
    );
    refuse(
        &mut s,
        "sound.audible",
        json!({"at": at, "at_tick": -1}),
        &["at_tick"],
    );
}

#[test]
fn sound_audible_names_the_surface_of_a_step() {
    // A pavement of stone on grass; a walker crosses it, and a listener beside the way
    // hears each step with the surface under the foot.
    let mut s = Session::new(gamecraft_world::World::new("range", 5));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 1}),
    );
    run(&mut s, "sound.set", json!({}));
    // The ground is grass and the pavement stone: the materials are the file's to name.
    let mut world = s.document().clone();
    world.terrain.as_mut().unwrap().material = Some("grass".into());
    let material = |json: &str| serde_json::from_str::<gamecraft_world::Material>(json).unwrap();
    world.materials.insert(
        "stone".into(),
        material(
            "{\"resistance_mpa\": 450.0, \"hard\": true, \"ricochet_deg\": 20.0, \
              \"deflect_mrad_per_m\": 250.0}",
        ),
    );
    world.materials.insert(
        "grass".into(),
        material(
            "{\"resistance_mpa\": 100.0, \"ricochet_deg\": 20.0, \"deflect_mrad_per_m\": 500.0}",
        ),
    );
    s.replace_document(world);
    run(
        &mut s,
        "entity.add",
        json!({"name": "Pavement", "position": [0, 0.05, -4], "components": [
            {"type": "shape", "kind": "box", "size": [4, 0.1, 4], "solid": true},
            {"type": "material", "material": "stone"}
        ]}),
    );
    run(
        &mut s,
        "entity.add",
        json!({"name": "Walker", "at": [0, 0], "components": [{"type": "character"}]}),
    );
    run(&mut s, "sim.start", json!({}));
    run(&mut s, "sim.step", json!({"ticks": 1}));
    run(
        &mut s,
        "sim.input",
        json!({"entity": "Walker", "forward": 1, "yaw_deg": 0}),
    );
    let walker = named(&s, "Walker");
    let at = json!([0.0, 0.0, 0.0]);
    let mut seen = Vec::new();
    for _ in 0..200 {
        run(&mut s, "sim.step", json!({"ticks": 1}));
        let r = run(&mut s, "sound.audible", json!({"at": at, "radius": 20}));
        for step in r["sounds"].as_array().into_iter().flatten() {
            if step["kind"] == "footstep" && step["source"] == walker {
                seen.push((step["point"][2].as_f64().unwrap(), step["surface"].clone()));
            }
        }
    }
    assert!(seen.len() >= 4, "{seen:?}");
    seen.dedup();
    // The pavement lies from 2 m to 6 m along the way (z from -2 to -6).
    for (z, surface) in &seen {
        let stone = *z <= -2.0 && *z >= -6.0;
        assert_eq!(
            surface,
            &json!(if stone { "stone" } else { "grass" }),
            "a step at z = {z}: {seen:?}"
        );
    }
    assert!(seen.iter().any(|(_, s)| s == "stone"), "{seen:?}");
}
