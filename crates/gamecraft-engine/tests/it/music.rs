//! Music as data and as commands (`docs/design/sound.md`, *Music and the mixer*): tracks
//! listed in the world, `music.play` crossfading, `music.stop` fading out, `music.state`
//! telling what plays; a trigger that starts a track; and nothing of it in the world, the
//! journal or the state hash.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{example, playing, refuse};
use gamecraft_engine::Session;
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

fn add_menu(s: &mut Session) {
    run(
        s,
        "music.add",
        json!({"id": "menu", "files": ["assets/music/menu.ogg"]}),
    );
}

fn add_alarm(s: &mut Session) {
    run(
        s,
        "music.add",
        json!({"id": "alarm", "files": ["assets/music/alarm-1.wav", "assets/music/alarm-2.wav"], "loop": false, "volume_db": -6, "bus": "ui"}),
    );
}

#[test]
fn a_track_is_data_with_its_files_loop_volume_and_bus() {
    let mut s = example();
    let added = run(
        &mut s,
        "music.add",
        json!({"id": "menu", "files": ["assets/music/menu.ogg"]}),
    );
    assert_eq!(
        added,
        json!({"track": {"id": "menu", "files": ["assets/music/menu.ogg"], "loop": true, "volume_db": 0.0, "bus": "music"}})
    );
    add_alarm(&mut s);
    let tracks = s.document().audio.as_ref().unwrap().music.clone();
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[1].bus.as_deref(), Some("ui"));
    assert!(!tracks[1].loop_);
    let text = s.document().to_json().unwrap();
    assert!(
        text.contains("\"assets/music/alarm-2.wav\""),
        "the files are in the document: {text}"
    );
    assert_eq!(
        run(&mut s, "world.inspect", json!({}))["audio"]["music"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    // Removed, and the entry with the last of it.
    assert_eq!(
        run(&mut s, "music.remove", json!({"id": "alarm"})),
        json!({"removed": "alarm"})
    );
    run(&mut s, "music.remove", json!({"id": "menu"}));
    assert!(s.document().audio.is_none());
}

#[test]
fn bad_tracks_and_bad_parameters_name_the_field() {
    let mut s = example();
    add_menu(&mut s);
    refuse(
        &mut s,
        "music.add",
        json!({"id": "menu", "files": ["assets/music/other.ogg"]}),
        &["the track \"menu\" exists; remove it with music.remove"],
    );
    refuse(
        &mut s,
        "music.add",
        json!({"id": "bad id", "files": ["assets/music/a.ogg"]}),
        &["`id` is \"bad id\": a track's id is 1 to 64"],
    );
    refuse(
        &mut s,
        "music.add",
        json!({"id": "x", "files": "assets/music/a.ogg"}),
        &["`files` must be array, got the string \"assets/music/a.ogg\""],
    );
    refuse(
        &mut s,
        "music.add",
        json!({"id": "x", "files": []}),
        &["`files` holds 0: a track plays 1 to 64 files"],
    );
    refuse(
        &mut s,
        "music.add",
        json!({"id": "x", "files": [7]}),
        &["`files[0]` must be a string, a path under assets/, got the number 7"],
    );
    refuse(
        &mut s,
        "music.add",
        json!({"id": "x", "files": ["music/menu.ogg"]}),
        &["`files[0]` is \"music/menu.ogg\": a path under assets/ to a .wav or an .ogg (Vorbis)"],
    );
    refuse(
        &mut s,
        "music.add",
        json!({"id": "x", "files": ["assets/music/menu.mp3"]}),
        &["`files[0]` is \"assets/music/menu.mp3\""],
    );
    refuse(
        &mut s,
        "music.add",
        json!({"id": "x", "files": ["assets/music/a.ogg"], "bus": "musik"}),
        &["`bus` is \"musik\": no bus has that name; the buses are master, effects"],
    );
    refuse(
        &mut s,
        "music.add",
        json!({"id": "x", "files": ["assets/music/a.ogg"], "volume_db": 13}),
        &["`volume_db` is 13; it must be a number of decibels from -80 to 12"],
    );
    refuse(
        &mut s,
        "music.add",
        json!({"id": "x", "files": ["assets/music/a.ogg"], "loud": 1}),
        &["unknown parameter `loud`"],
    );
    refuse(
        &mut s,
        "music.remove",
        json!({"id": "menue"}),
        &["no track has the id \"menue\"; did you mean `menu`?; the tracks are menu"],
    );
    refuse(
        &mut s,
        "music.remove",
        json!({"id": "alarm"}),
        &["no track has the id \"alarm\"; the tracks are menu"],
    );
    refuse(&mut s, "music.remove", json!({}), &["missing `id`"]);
}

#[test]
fn playing_crossfades_and_the_state_tells_it() {
    let mut s = example();
    add_menu(&mut s);
    add_alarm(&mut s);
    // Nothing plays.
    assert_eq!(
        run(&mut s, "music.state", json!({})),
        json!({"time_s": 0.0, "track": null, "position_s": null, "fade": null})
    );
    // The first track starts at once: there is nothing to fade from.
    let state = run(&mut s, "music.play", json!({"track": "menu"}));
    assert_eq!(
        state,
        json!({"time_s": 0.0, "track": "menu", "position_s": 0.0, "fade": null})
    );
    assert!(s.document().audio.as_ref().unwrap().music.len() == 2);
    s.advance_debug_wall_time(0.5);
    assert_eq!(
        run(&mut s, "music.state", json!({})),
        json!({"time_s": 0.5, "track": "menu", "position_s": 0.5, "fade": null})
    );
    // The second crossfades in over two seconds: equal power.
    let state = run(&mut s, "music.play", json!({"track": "alarm", "fade_s": 2}));
    assert_eq!(
        state,
        json!({
            "time_s": 0.5, "track": "alarm", "position_s": 0.0,
            "fade": {"from": "menu", "from_position_s": 0.5, "outgoing_gain": 1.0, "incoming_gain": 0.0,
                     "elapsed_s": 0.0, "duration_s": 2.0, "remaining_s": 2.0}
        })
    );
    s.advance_debug_wall_time(1.0);
    let state = run(&mut s, "music.state", json!({}));
    assert_eq!(state["position_s"], 1.0);
    assert_eq!(state["fade"]["elapsed_s"], 1.0);
    assert_eq!(state["fade"]["remaining_s"], 1.0);
    assert_eq!(state["fade"]["from_position_s"], 1.5);
    assert_eq!(state["fade"]["outgoing_gain"], 0.707);
    assert_eq!(state["fade"]["incoming_gain"], 0.707);
    s.advance_debug_wall_time(1.0);
    assert_eq!(
        run(&mut s, "music.state", json!({})),
        json!({"time_s": 2.5, "track": "alarm", "position_s": 2.0, "fade": null})
    );
    // The track that plays keeps its place.
    let state = run(&mut s, "music.play", json!({"track": "alarm", "fade_s": 1}));
    assert_eq!(state["position_s"], 2.0);
    assert_eq!(state["fade"], json!(null));
    // Stopping fades out in a second.
    let state = run(&mut s, "music.stop", json!({"fade_s": 1}));
    assert_eq!(state["track"], json!(null));
    assert_eq!(state["fade"]["from"], "alarm");
    assert_eq!(state["fade"]["from_position_s"], 2.0);
    s.advance_debug_wall_time(1.0);
    assert_eq!(
        run(&mut s, "music.state", json!({})),
        json!({"time_s": 3.5, "track": null, "position_s": null, "fade": null})
    );
    // A stop while nothing plays changes nothing.
    assert_eq!(run(&mut s, "music.stop", json!({}))["track"], json!(null));
    // Without a fade: at once, also from a fade under way.
    run(&mut s, "music.play", json!({"track": "menu"}));
    run(&mut s, "music.play", json!({"track": "alarm"}));
    let state = run(&mut s, "music.play", json!({"track": "menu", "fade_s": 0}));
    assert_eq!(state["fade"], json!(null));
    assert_eq!(state["track"], "menu");
    assert_eq!(
        run(&mut s, "music.stop", json!({"fade_s": 0}))["fade"],
        json!(null)
    );
    // The errors.
    refuse(
        &mut s,
        "music.play",
        json!({"track": "menue"}),
        &["no track has the id \"menue\"; did you mean `menu`?; the tracks are menu, alarm"],
    );
    refuse(
        &mut s,
        "music.play",
        json!({"track": "menu", "fade_s": -1}),
        &["`fade_s` is -1; it must be a number of seconds from 0 to 60"],
    );
    refuse(
        &mut s,
        "music.stop",
        json!({"fade_s": 61}),
        &["`fade_s` is 61"],
    );
    refuse(
        &mut s,
        "music.state",
        json!({"x": 1}),
        &["takes no parameters"],
    );
}

#[test]
fn a_world_without_tracks_names_the_lists() {
    let mut s = example();
    refuse(
        &mut s,
        "music.play",
        json!({"track": "menu"}),
        &["no track has the id \"menu\"; the world lists no tracks (music.add)"],
    );
    assert_eq!(
        run(&mut s, "music.stop", json!({})),
        json!({"time_s": 0.0, "track": null, "position_s": null, "fade": null})
    );
}

#[test]
fn while_playing_the_ticks_are_the_clock_and_a_trigger_may_start_it() {
    let mut s = playing();
    add_menu(&mut s);
    add_alarm(&mut s);
    run(&mut s, "music.play", json!({"track": "menu"}));
    s.advance_debug_wall_time(30.0);
    assert_eq!(
        run(&mut s, "music.state", json!({}))["position_s"],
        0.0,
        "the wall time a host hands over does not count while playing"
    );
    run(&mut s, "sim.step", json!({"ticks": 60}));
    assert_eq!(run(&mut s, "music.state", json!({}))["position_s"], 1.0);
    // A trigger at the start plays a track; two runs that play different music hash the same.
    let mut a = example();
    let mut b = example();
    for s in [&mut a, &mut b] {
        add_menu(s);
        add_alarm(s);
        run(
            s,
            "trigger.add",
            json!({"id": "tune", "when": {"event": "start"},
                    "do": [{"command": "music.play", "params": {"track": "menu"}}]}),
        );
    }
    run(&mut a, "sim.start", json!({}));
    run(&mut b, "sim.start", json!({}));
    assert_eq!(run(&mut a, "music.state", json!({}))["track"], "menu");
    run(&mut a, "music.stop", json!({"fade_s": 0}));
    run(&mut a, "music.play", json!({"track": "alarm", "fade_s": 1}));
    run(&mut a, "sim.step", json!({"ticks": 60}));
    run(&mut b, "sim.step", json!({"ticks": 60}));
    assert_eq!(run(&mut a, "music.state", json!({}))["track"], "alarm");
    assert_eq!(run(&mut b, "music.state", json!({}))["track"], "menu");
    assert_eq!(
        run(&mut a, "music.state", json!({}))["position_s"],
        1.0,
        "the start trigger plays from the first tick"
    );
    let ha = run(&mut a, "sim.state", json!({}))["hash"].clone();
    let hb = run(&mut b, "sim.state", json!({}))["hash"].clone();
    assert_eq!(ha, hb);
    // No step of it in the journal: undo depth is what it was, and undo leaves what plays.
    let mut c = example();
    add_menu(&mut c);
    let depth = common::undo_depth(&c);
    run(&mut c, "music.play", json!({"track": "menu"}));
    assert_eq!(common::undo_depth(&c), depth);
    c.undo().unwrap();
    assert_eq!(
        run(&mut c, "music.state", json!({}))["track"],
        "menu",
        "undo leaves what plays"
    );
    // Another document: nothing of the one before plays.
    let world = example().document().clone();
    c.replace_document(world);
    assert_eq!(run(&mut c, "music.state", json!({}))["track"], json!(null));
}
