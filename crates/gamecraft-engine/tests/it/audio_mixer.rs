//! The mixer as commands (`docs/design/sound.md`, *Music and the mixer*): buses added, set
//! with a fade, listed and removed; ducks as data; what the errors name; and that none of it
//! is in the state hash.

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

/// The bus `name` of an `audio.bus.list` answer.
fn bus<'a>(list: &'a Value, name: &str) -> &'a Value {
    list["buses"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["name"] == name)
        .unwrap_or_else(|| panic!("no bus {name} in {list}"))
}

fn names(list: &Value) -> Vec<&str> {
    list["buses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["name"].as_str().unwrap())
        .collect()
}

fn level(s: &mut Session, name: &str) -> f64 {
    let list = run(s, "audio.bus.list", json!({}));
    bus(&list, name)["level_db"].as_f64().unwrap()
}

#[test]
fn every_world_starts_with_the_five_buses_at_unity() {
    let mut s = example();
    let list = run(&mut s, "audio.bus.list", json!({}));
    assert_eq!(list["time_s"], 0.0);
    assert_eq!(names(&list), ["master", "effects", "music", "ui", "voice"]);
    assert_eq!(
        bus(&list, "master"),
        &json!({
            "name": "master", "parent": null, "builtin": true, "volume_db": 0.0,
            "muted": false, "level_db": 0.0, "gain_db": 0.0, "fade": null, "ducked_by": [],
            "player": 1.0
        })
    );
    assert_eq!(bus(&list, "music")["parent"], "master");
    assert_eq!(bus(&list, "voice")["builtin"], true);
    // Nothing of it is in the document.
    assert!(s.document().audio.is_none());
    assert_eq!(
        run(&mut s, "world.inspect", json!({}))["audio"],
        json!(null)
    );
}

#[test]
fn a_bus_is_added_under_another_set_and_removed_as_the_document() {
    let mut s = example();
    let added = run(
        &mut s,
        "audio.bus.add",
        json!({"name": "ambience", "parent": "music", "volume_db": -6}),
    );
    assert_eq!(
        added,
        json!({"bus": {"name": "ambience", "parent": "music", "volume_db": -6.0, "muted": false}})
    );
    run(
        &mut s,
        "audio.bus.add",
        json!({"name": "rain", "parent": "master", "muted": true}),
    );
    run(
        &mut s,
        "audio.bus.add",
        json!({"name": "drip", "parent": "ambience"}),
    );
    let list = run(&mut s, "audio.bus.list", json!({}));
    assert_eq!(
        bus(&list, "ambience"),
        &json!({
            "name": "ambience", "parent": "music", "builtin": false, "volume_db": -6.0,
            "muted": false, "level_db": -6.0, "gain_db": -6.0, "fade": null, "ducked_by": [],
            "player": 1.0
        })
    );
    assert_eq!(bus(&list, "rain")["parent"], "master");
    assert_eq!(bus(&list, "rain")["muted"], true);
    assert_eq!(
        bus(&list, "rain")["gain_db"],
        json!(null),
        "muted is silence"
    );
    assert_eq!(bus(&list, "drip")["gain_db"], -6.0, "under ambience");
    assert_eq!(names(&list).len(), 8);
    // A listed bus is the document's: the entry, the text and `world.inspect` hold it.
    let audio = s.document().audio.as_ref().unwrap();
    let listed: Vec<&str> = audio.buses.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(listed, ["ambience", "rain", "drip"]);
    let text = s.document().to_json().unwrap();
    assert!(text.contains("\"audio\": {"), "{text}");
    let inspect = run(&mut s, "world.inspect", json!({}));
    assert_eq!(inspect["audio"]["buses"].as_array().unwrap().len(), 3);
    // The bus it feeds down 6 dB: what feeds it gives -12 dB, the rest is as it was.
    let set = run(
        &mut s,
        "audio.bus.set",
        json!({"bus": "music", "volume_db": -6}),
    );
    assert_eq!(set["fade"], json!(null), "no fade asked");
    assert_eq!(set["bus"]["volume_db"], -6.0);
    let list = run(&mut s, "audio.bus.list", json!({}));
    assert_eq!(bus(&list, "ambience")["gain_db"], -12.0);
    assert_eq!(bus(&list, "drip")["gain_db"], -12.0);
    assert_eq!(bus(&list, "music")["gain_db"], -6.0);
    assert_eq!(bus(&list, "effects")["gain_db"], 0.0);
    assert_eq!(s.document().audio.as_ref().unwrap().buses.len(), 4);
    // Undo the set, then the adds; redo puts them back.
    s.undo().unwrap();
    let list = run(&mut s, "audio.bus.list", json!({}));
    assert_eq!(bus(&list, "drip")["gain_db"], -6.0);
    assert_eq!(bus(&list, "music")["builtin"], json!(true));
    s.redo().unwrap();
    assert_eq!(
        bus(&run(&mut s, "audio.bus.list", json!({})), "drip")["gain_db"],
        -12.0
    );
    // The engine's buses stay; a bus others feed stays until they are moved.
    refuse(
        &mut s,
        "audio.bus.remove",
        json!({"bus": "music"}),
        &["\"music\" is one of the engine's buses (master, effects, music, ui and voice)"],
    );
    refuse(
        &mut s,
        "audio.bus.remove",
        json!({"bus": "ambience"}),
        &["the buses drip feed \"ambience\""],
    );
    assert_eq!(
        run(&mut s, "audio.bus.remove", json!({"bus": "drip"})),
        json!({"removed": "drip"})
    );
    run(&mut s, "audio.bus.remove", json!({"bus": "ambience"}));
    run(&mut s, "audio.bus.remove", json!({"bus": "rain"}));
    // The set of the engine's `music` stays as an entry, until it is back at its defaults.
    let listed: Vec<&str> = s
        .document()
        .audio
        .as_ref()
        .unwrap()
        .buses
        .iter()
        .map(|b| b.name.as_str())
        .collect();
    assert_eq!(listed, ["music"]);
    run(
        &mut s,
        "audio.bus.set",
        json!({"bus": "music", "volume_db": 0}),
    );
    assert!(
        s.document().audio.is_none(),
        "the entry went with the last of it"
    );
    assert_eq!(
        run(&mut s, "world.inspect", json!({}))["audio"],
        json!(null)
    );
    let list = run(&mut s, "audio.bus.list", json!({}));
    assert_eq!(names(&list), ["master", "effects", "music", "ui", "voice"]);
    // Undo takes the last set and the three removals back.
    s.undo().unwrap();
    s.undo().unwrap();
    s.undo().unwrap();
    s.undo().unwrap();
    assert_eq!(names(&run(&mut s, "audio.bus.list", json!({}))).len(), 8);
}

#[test]
fn a_set_fades_what_sounds_and_the_document_has_it_at_once() {
    let mut s = example();
    let r = run(
        &mut s,
        "audio.bus.set",
        json!({"bus": "music", "volume_db": -6, "fade_s": 1}),
    );
    assert_eq!(r["bus"]["volume_db"], -6.0);
    assert_eq!(
        r["fade"],
        json!({"from_db": 0.0, "to_db": -6.0, "elapsed_s": 0.0, "duration_s": 1.0, "remaining_s": 1.0})
    );
    // Straight in decibels: at the start the level is what it was, though the document says -6.
    assert_eq!(level(&mut s, "music"), 0.0);
    s.advance_debug_wall_time(0.5);
    let list = run(&mut s, "audio.bus.list", json!({}));
    assert_eq!(bus(&list, "music")["level_db"], -3.0);
    assert_eq!(bus(&list, "music")["gain_db"], -3.0);
    assert_eq!(bus(&list, "music")["fade"]["remaining_s"], 0.5);
    s.advance_debug_wall_time(0.6);
    let list = run(&mut s, "audio.bus.list", json!({}));
    assert_eq!(bus(&list, "music")["level_db"], -6.0);
    assert_eq!(bus(&list, "music")["fade"], json!(null));
    // A fade under way starts the next one from where the level is.
    run(
        &mut s,
        "audio.bus.set",
        json!({"bus": "music", "volume_db": -12, "fade_s": 1}),
    );
    s.advance_debug_wall_time(0.25);
    assert_eq!(level(&mut s, "music"), -7.5);
    run(
        &mut s,
        "audio.bus.set",
        json!({"bus": "music", "volume_db": 0, "fade_s": 1}),
    );
    assert_eq!(level(&mut s, "music"), -7.5, "from where it was");
    s.advance_debug_wall_time(0.5);
    assert_eq!(level(&mut s, "music"), -3.75);
    // Muting fades to silence: the document mutes at once, what sounds goes down to the
    // mixer's floor and is silent once the fade is over.
    run(
        &mut s,
        "audio.bus.set",
        json!({"bus": "music", "muted": true, "fade_s": 1}),
    );
    assert!(s.document().audio.as_ref().unwrap().buses[0].muted);
    let list = run(&mut s, "audio.bus.list", json!({}));
    assert_eq!(bus(&list, "music")["level_db"], -3.75, "still sounding");
    assert_eq!(
        bus(&list, "music")["fade"]["to_db"],
        json!(null),
        "to silence"
    );
    s.advance_debug_wall_time(1.1);
    let list = run(&mut s, "audio.bus.list", json!({}));
    assert_eq!(bus(&list, "music")["level_db"], json!(null));
    assert_eq!(bus(&list, "music")["gain_db"], json!(null));
    // Unmuting rises from the floor.
    run(
        &mut s,
        "audio.bus.set",
        json!({"bus": "music", "muted": false, "fade_s": 1}),
    );
    assert_eq!(level(&mut s, "music"), -80.0);
    s.advance_debug_wall_time(0.5);
    assert_eq!(level(&mut s, "music"), -40.0);
    s.advance_debug_wall_time(0.6);
    assert_eq!(level(&mut s, "music"), 0.0);
    // While playing the ticks are the clock: the wall time a host hands over does not count.
    let mut s = playing();
    run(
        &mut s,
        "audio.bus.set",
        json!({"bus": "effects", "volume_db": -6, "fade_s": 1}),
    );
    s.advance_debug_wall_time(5.0);
    assert_eq!(level(&mut s, "effects"), 0.0);
    run(&mut s, "sim.step", json!({"ticks": 30}));
    assert_eq!(level(&mut s, "effects"), -3.0);
    run(&mut s, "sim.step", json!({"ticks": 30}));
    assert_eq!(level(&mut s, "effects"), -6.0);
}

#[test]
fn a_duck_is_data_replaced_and_removed() {
    let mut s = example();
    let duck = json!({"bus": "music", "under": "voice", "amount_db": -12, "attack_s": 0.2, "release_s": 1.0});
    let r = run(&mut s, "audio.duck", duck.clone());
    assert_eq!(
        r,
        json!({"duck": {"bus": "music", "under": "voice", "amount_db": -12.0, "attack_s": 0.2, "release_s": 1.0}})
    );
    let list = run(&mut s, "audio.bus.list", json!({}));
    assert_eq!(
        bus(&list, "music")["ducked_by"],
        json!([{"under": "voice", "amount_db": -12.0, "attack_s": 0.2, "release_s": 1.0}])
    );
    assert_eq!(bus(&list, "voice")["ducked_by"], json!([]));
    // The same pair again replaces the duck.
    let mut again = duck.clone();
    again["amount_db"] = json!(-6);
    run(&mut s, "audio.duck", again);
    let ducks = s.document().audio.as_ref().unwrap().ducks.clone();
    assert_eq!(ducks.len(), 1);
    assert_eq!(ducks[0].amount_db, -6.0);
    // On a running world it acts at once and the document is untouched.
    let mut p = playing();
    run(&mut p, "audio.duck", duck);
    assert!(p.document().audio.is_none());
    assert_eq!(p.current_world().audio.as_ref().unwrap().ducks.len(), 1);
    // The errors name the field.
    refuse(
        &mut s,
        "audio.duck",
        json!({"bus": "music", "under": "music", "amount_db": -6, "attack_s": 0.2, "release_s": 1}),
        &["`under` is \"music\": a bus does not duck under itself"],
    );
    refuse(
        &mut s,
        "audio.duck",
        json!({"bus": "nope", "under": "voice", "amount_db": -6, "attack_s": 0.2, "release_s": 1}),
        &["`bus` is \"nope\": no bus has that name"],
    );
    refuse(
        &mut s,
        "audio.duck",
        json!({"bus": "music", "under": "voice", "amount_db": 6, "attack_s": 0.2, "release_s": 1}),
        &["`amount_db` is 6; it must be a number of decibels from -80 (to silence) to 0 (none)"],
    );
    refuse(
        &mut s,
        "audio.duck",
        json!({"bus": "music", "under": "voice", "amount_db": -6, "attack_s": -1, "release_s": 1}),
        &["`attack_s` is -1"],
    );
    refuse(
        &mut s,
        "audio.duck",
        json!({"bus": "music", "under": "voice", "amount_db": -6, "attack_s": 0.2, "release_s": 61}),
        &["`release_s` is 61"],
    );
    refuse(
        &mut s,
        "audio.duck",
        json!({"bus": "music", "under": "voice", "amount_db": -6, "attack_s": 0.2}),
        &["missing `release_s`"],
    );
    // Removed, then no more.
    assert_eq!(
        run(
            &mut s,
            "audio.duck.remove",
            json!({"bus": "music", "under": "voice"})
        ),
        json!({"removed": true})
    );
    assert!(s.document().audio.is_none());
    refuse(
        &mut s,
        "audio.duck.remove",
        json!({"bus": "music", "under": "voice"}),
        &["no duck turns \"music\" down under \"voice\"; the ducks are none"],
    );
    refuse(
        &mut s,
        "audio.duck.remove",
        json!({"bus": "nope", "under": "voice"}),
        &["`bus` is \"nope\""],
    );
    refuse(
        &mut s,
        "audio.duck.remove",
        json!({"bus": "music"}),
        &["missing `under`"],
    );
}

#[test]
fn bad_parameters_name_the_parameter() {
    let mut s = example();
    refuse(
        &mut s,
        "audio.bus.add",
        json!({"name": "bad name"}),
        &["`name` is \"bad name\": a bus's name is 1 to 64"],
    );
    refuse(
        &mut s,
        "audio.bus.add",
        json!({"name": "x", "parent": "wether"}),
        &["`parent` is \"wether\": no bus has that name; the buses are master, effects"],
    );
    refuse(
        &mut s,
        "audio.bus.add",
        json!({"name": "music"}),
        &["the bus \"music\" exists; change it with audio.bus.set"],
    );
    refuse(
        &mut s,
        "audio.bus.add",
        json!({"name": "x", "volume_db": 13}),
        &["`volume_db` is 13; it must be a number of decibels from -80 to 12"],
    );
    refuse(
        &mut s,
        "audio.bus.add",
        json!({"name": "x", "loud": 1}),
        &["unknown parameter `loud`"],
    );
    refuse(&mut s, "audio.bus.add", json!({}), &["missing `name`"]);
    refuse(
        &mut s,
        "audio.bus.add",
        json!({"name": 5}),
        &["`name` must be string, got the number 5"],
    );
    refuse(
        &mut s,
        "audio.bus.set",
        json!({"bus": "music", "fade_s": 1}),
        &["give volume_db or muted (or both); fade_s only says how fast"],
    );
    refuse(
        &mut s,
        "audio.bus.set",
        json!({"bus": "music", "volume_db": -6, "fade_s": -1}),
        &["`fade_s` is -1"],
    );
    refuse(
        &mut s,
        "audio.bus.set",
        json!({"bus": "music", "volume_db": -81}),
        &["`volume_db` is -81"],
    );
    refuse(
        &mut s,
        "audio.bus.set",
        json!({"bus": "music", "muted": "yes"}),
        &["`muted` must be boolean, got the string \"yes\""],
    );
    refuse(
        &mut s,
        "audio.bus.set",
        json!({"bus": "musik", "volume_db": -3}),
        &[
            "`bus` is \"musik\": no bus has that name; did you mean `music`?; the buses are \
             master, effects, music, ui, voice",
        ],
    );
    refuse(
        &mut s,
        "audio.bus.remove",
        json!({"bus": "nope"}),
        &["`bus` is \"nope\""],
    );
    refuse(
        &mut s,
        "audio.bus.list",
        json!({"x": 1}),
        &["takes no parameters"],
    );
    // Fifteen buses under master is the deepest a chain goes (the sixteenth, with master).
    for i in 0..15 {
        let params = if i == 0 {
            json!({"name": "b00"})
        } else {
            json!({"name": format!("b{i:02}"), "parent": format!("b{:02}", i - 1)})
        };
        run(&mut s, "audio.bus.add", params);
    }
    refuse(
        &mut s,
        "audio.bus.add",
        json!({"name": "one_more", "parent": "b14"}),
        &[
            "audio.buses[15].parent is b14; every chain of parents ends at master within 16 \
             buses, and no bus is its own ancestor (one_more -> b14 -> b13",
        ],
    );
}

#[test]
fn the_player_volumes_are_the_sessions_and_the_menu_lists_them() {
    let mut s = example();
    let r = run(
        &mut s,
        "audio.player.set",
        json!({"bus": "music", "volume": 0.5}),
    );
    assert_eq!(r, json!({"bus": "music", "volume": 0.5}));
    assert_eq!(
        bus(&run(&mut s, "audio.bus.list", json!({})), "music")["player"],
        0.5
    );
    assert!(s.document().audio.is_none(), "never the world's");
    assert!(!s.can_undo(), "no undo step");
    assert_eq!(s.player_volume("music"), 0.5);
    assert_eq!(s.player_volume("effects"), 1.0);
    assert_eq!(s.player_volume_revision(), 1);
    // The same again moves nothing; another bus counts; a bus of the world's too.
    run(
        &mut s,
        "audio.player.set",
        json!({"bus": "music", "volume": 0.5}),
    );
    assert_eq!(s.player_volume_revision(), 1);
    run(
        &mut s,
        "audio.player.set",
        json!({"bus": "effects", "volume": 0}),
    );
    run(&mut s, "audio.bus.add", json!({"name": "ambience"}));
    run(
        &mut s,
        "audio.player.set",
        json!({"bus": "ambience", "volume": 0.25}),
    );
    assert_eq!(s.player_volume_revision(), 3);
    assert_eq!(s.player_volume("ambience"), 0.25);
    // The menu shows its four sliders, the player's values in them.
    run(&mut s, "ui.open", json!({"screen": "pause"}));
    assert_eq!(
        run(&mut s, "ui.state", json!({}))["mixer"],
        json!([
            {"bus": "master", "label": "Master", "volume": 1.0},
            {"bus": "music", "label": "Music", "volume": 0.5},
            {"bus": "effects", "label": "Effects", "volume": 0.0},
            {"bus": "ui", "label": "Interface", "volume": 1.0}
        ])
    );
    // The errors name the field.
    refuse(
        &mut s,
        "audio.player.set",
        json!({"bus": "nope", "volume": 1}),
        &["`bus` is \"nope\""],
    );
    refuse(
        &mut s,
        "audio.player.set",
        json!({"bus": "music", "volume": 1.5}),
        &["`volume` is 1.5; it must be a number from 0 (silence) to 1"],
    );
    refuse(
        &mut s,
        "audio.player.set",
        json!({"bus": "music"}),
        &["missing `volume` (number)"],
    );
    refuse(
        &mut s,
        "audio.player.set",
        json!({"bus": "music", "volume": "half"}),
        &["`volume` must be number"],
    );
}

#[test]
fn none_of_it_moves_the_state_hash() {
    // Buses, ducks and tracks are the world's (both worlds have them); what plays is not.
    let mut a = playing();
    let mut b = playing();
    for s in [&mut a, &mut b] {
        run(
            s,
            "music.add",
            json!({"id": "menu", "files": ["assets/music/menu.ogg"]}),
        );
        run(
            s,
            "audio.bus.add",
            json!({"name": "ambience", "parent": "music"}),
        );
        run(
            s,
            "audio.bus.set",
            json!({"bus": "music", "volume_db": -12, "fade_s": 2}),
        );
        run(
            s,
            "audio.duck",
            json!({"bus": "music", "under": "voice", "amount_db": -6, "attack_s": 0.1, "release_s": 0.1}),
        );
    }
    run(&mut a, "music.play", json!({"track": "menu", "fade_s": 2}));
    run(&mut a, "music.stop", json!({"fade_s": 1}));
    run(&mut a, "music.play", json!({"track": "menu"}));
    run(
        &mut a,
        "audio.player.set",
        json!({"bus": "music", "volume": 0.5}),
    );
    run(&mut b, "sim.step", json!({"ticks": 120}));
    run(&mut a, "sim.step", json!({"ticks": 120}));
    let expected = run(&mut b, "sim.state", json!({}));
    let actual = run(&mut a, "sim.state", json!({}));
    assert_eq!(actual["hash"], expected["hash"]);
    assert_eq!(run(&mut a, "music.state", json!({}))["track"], "menu");
    assert_eq!(run(&mut b, "music.state", json!({}))["track"], json!(null));
    assert_eq!(
        bus(&run(&mut a, "audio.bus.list", json!({})), "music")["level_db"],
        -12.0,
        "two seconds of ticks took the fade to its end"
    );
}
