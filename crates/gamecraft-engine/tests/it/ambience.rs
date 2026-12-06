//! Ambience by weather and place as a command (`docs/design/sound.md`, *Ambience*): which
//! layers of the pack sound at what share by the world's weather and the listener's audio
//! zone, crossfaded on the session's clock; how a layer sounds in a place (its volume and
//! its low-pass there, crossfaded too); what the errors name; and that none of it is in the
//! state hash or in the journal.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_project::AmbienceLayer;
use gamecraft_world::World;
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// Three layers of a pack: rain by the rain, birds outdoors, a room tone indoors.
fn layers() -> Vec<AmbienceLayer> {
    [
        r#"{"name": "rain", "files": ["assets/s/amb_rain.wav"], "fade_s": 2,
            "weather": {"rain": [0.2, 0.8]}}"#,
        r#"{"name": "birds", "files": ["assets/s/amb_birds.wav"],
            "environment": ["open", "street"]}"#,
        r#"{"name": "room", "files": ["assets/s/amb_room.wav"], "volume_db": -6, "fade_s": 1,
            "environment": ["interior_small"]}"#,
    ]
    .iter()
    .map(|text| serde_json::from_str(text).unwrap())
    .collect()
}

const INSIDE: [f64; 3] = [0.0, 1.5, 0.0];
const OUTSIDE: [f64; 3] = [30.0, 1.5, 0.0];

/// A session of an empty world with the layers handed over and a room at the origin, not
/// playing.
fn ambience() -> Session {
    let mut s = Session::new(World::new("ambience", 5));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 1}),
    );
    s.set_ambience(layers());
    run(
        &mut s,
        "entity.add",
        json!({"name": "Room", "at": [0, 0], "components": [
            {"type": "audio_zone", "shape": "box", "size": [8, 8], "height_m": 3,
             "environment": "interior_small"}
        ]}),
    );
    s
}

fn state(s: &mut Session, at: Option<[f64; 3]>) -> Value {
    let params = match at {
        Some(at) => json!({"at": at}),
        None => json!({}),
    };
    run(s, "audio.ambience.state", params)
}

/// The layer `name` of an `audio.ambience.state` answer.
fn layer<'a>(state: &'a Value, name: &str) -> &'a Value {
    state["layers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["name"] == name)
        .unwrap_or_else(|| panic!("no layer {name} in {state}"))
}

fn gain(state: &Value, name: &str) -> f64 {
    layer(state, name)["gain"].as_f64().unwrap()
}

fn target(state: &Value, name: &str) -> f64 {
    layer(state, name)["target"].as_f64().unwrap()
}

fn step(s: &mut Session, ticks: u64) {
    run(s, "sim.step", json!({"ticks": ticks}));
}

#[test]
fn without_layers_the_state_says_why_and_names_the_weather() {
    let mut s = Session::new(World::new("quiet", 5));
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!(v["layers"], json!([]), "{v}");
    assert!(
        v["why"].as_str().unwrap().contains("no ambience layer"),
        "{v}"
    );
    assert_eq!(v["at"], json!(OUTSIDE));
    assert_eq!(v["environment"], "open", "outside every zone: the default");
    assert_eq!(v["time_s"], 0.0);
    // The world's weather, as it stands: the defaults.
    let weather = &v["weather"];
    assert_eq!(weather["rain"], 0.0);
    assert_eq!(weather["wind_speed_mps"], 3.0);
    assert_eq!(weather["time_of_day_h"], 14.0);
    // Left out with no ear set: no point is known, and the default environment.
    let v = state(&mut s, None);
    assert_eq!(v["at"], Value::Null, "{v}");
    assert_eq!(v["environment"], "open");
    // Not a point: refused, naming `at`.
    refuse(
        &mut s,
        "audio.ambience.state",
        json!({"at": [1, "a", 3]}),
        &["`at`"],
    );
}

#[test]
fn a_layer_fades_in_where_it_is_heard_and_the_rain_comes_up_with_the_rain() {
    let mut s = ambience();
    run(&mut s, "sim.start", json!({}));
    // At the first ask every layer starts silent; outdoors the birds are on their way up,
    // the rain waits for rain, and the room tone is not heard outdoors.
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!(v["at"], json!(OUTSIDE));
    assert_eq!(v["environment"], "open");
    assert_eq!(v["time_s"], 0.0, "nothing has ticked");
    assert_eq!(
        names_of(&v),
        ["rain", "birds", "room"],
        "in the pack's order"
    );
    assert_eq!((gain(&v, "birds"), target(&v, "birds")), (0.0, 1.0));
    assert_eq!(
        layer(&v, "birds")["fade"],
        json!({"elapsed_s": 0.0, "duration_s": 2.0, "remaining_s": 2.0})
    );
    assert_eq!((gain(&v, "rain"), target(&v, "rain")), (0.0, 0.0));
    assert_eq!((gain(&v, "room"), target(&v, "room")), (0.0, 0.0));
    assert_eq!(layer(&v, "room")["volume_db"], -6.0);
    assert_eq!(layer(&v, "room")["bus"], "effects", "the default bus");
    assert_eq!(layer(&v, "birds")["fade_s"], 2.0, "the default crossfade");
    assert_eq!(layer(&v, "room")["fade_s"], 1.0);
    assert_eq!(layer(&v, "rain")["fade_s"], 2.0);
    // Halfway through the crossfade, then whole and still.
    step(&mut s, 60);
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!(v["time_s"], 1.0);
    assert_eq!(gain(&v, "birds"), 0.5, "{v}");
    assert_eq!(layer(&v, "birds")["fade"]["elapsed_s"], 1.0);
    assert_eq!(layer(&v, "birds")["fade"]["remaining_s"], 1.0);
    step(&mut s, 60);
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!(gain(&v, "birds"), 1.0);
    assert_eq!(
        layer(&v, "birds")["fade"],
        Value::Null,
        "no crossfade under way"
    );
    // Rain turned on: the rain layer's gain rises over its crossfade, by the clock of the
    // running simulation.
    run(&mut s, "environment.set", json!({"rain": 1.0}));
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!(v["weather"]["rain"], 1.0);
    assert_eq!((gain(&v, "rain"), target(&v, "rain")), (0.0, 1.0));
    assert_eq!(layer(&v, "rain")["fade"]["elapsed_s"], 0.0);
    step(&mut s, 30);
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!(gain(&v, "rain"), 0.25, "{v}");
    step(&mut s, 30);
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!(gain(&v, "rain"), 0.5, "one second of two");
    step(&mut s, 60);
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!(gain(&v, "rain"), 1.0);
    // Drizzle, at 0.5: whole from 0.8 and silent below 0.2, so it goes to half, from where
    // it was: a quarter of the way down after a second.
    run(&mut s, "environment.set", json!({"rain": 0.5}));
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!((gain(&v, "rain"), target(&v, "rain")), (1.0, 0.5));
    step(&mut s, 60);
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!(gain(&v, "rain"), 0.75, "{v}");
    // And dry again: it goes down the same way, from where it is.
    run(&mut s, "environment.set", json!({"rain": 0.0}));
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!((gain(&v, "rain"), target(&v, "rain")), (0.75, 0.0));
    step(&mut s, 120);
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!(gain(&v, "rain"), 0.0);
    assert_eq!(layer(&v, "rain")["fade"], Value::Null);
}

fn names_of(v: &Value) -> Vec<&str> {
    v["layers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["name"].as_str().unwrap())
        .collect()
}

#[test]
fn indoors_the_outdoor_layer_falls_and_the_room_tone_rises() {
    let mut s = ambience();
    run(&mut s, "sim.start", json!({}));
    // Asked once, as the window asks every frame: the layers start from silence.
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!((gain(&v, "birds"), target(&v, "birds")), (0.0, 1.0));
    step(&mut s, 120);
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!(gain(&v, "birds"), 1.0, "outdoors, after its crossfade");
    assert_eq!(gain(&v, "room"), 0.0);
    // Inside the room: the birds are on their way out from where they were, the room tone
    // on its way in.
    let v = state(&mut s, Some(INSIDE));
    assert_eq!(v["environment"], "interior_small");
    assert_eq!((gain(&v, "birds"), target(&v, "birds")), (1.0, 0.0));
    assert_eq!((gain(&v, "room"), target(&v, "room")), (0.0, 1.0));
    step(&mut s, 60);
    let v = state(&mut s, Some(INSIDE));
    assert_eq!(gain(&v, "birds"), 0.5, "{v}");
    assert_eq!(gain(&v, "room"), 1.0);
    step(&mut s, 60);
    let v = state(&mut s, Some(INSIDE));
    assert_eq!(gain(&v, "birds"), 0.0);
    assert_eq!(layer(&v, "birds")["fade"], Value::Null);
    // Back outside: the other way round, from where each was.
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!((gain(&v, "birds"), target(&v, "birds")), (0.0, 1.0));
    assert_eq!((gain(&v, "room"), target(&v, "room")), (1.0, 0.0));
    // The host's ear stands for `at` when it is set: the same answers.
    run(&mut s, "sim.listen", json!({"at": INSIDE}));
    let v = state(&mut s, None);
    assert_eq!(v["at"], json!(INSIDE));
    assert_eq!(v["environment"], "interior_small");
    assert_eq!(target(&v, "room"), 1.0);
    // Nothing of it is the world's: no hash moves and the journal gets no entry (a `sim.step`
    // is recorded, as ever; the state is not).
    step(&mut s, 60);
    let before = s.live().unwrap().state_hash();
    let entries = s.journal().unwrap().entries.len();
    let _ = state(&mut s, None);
    let _ = state(&mut s, Some(OUTSIDE));
    let _ = state(&mut s, Some(INSIDE));
    assert_eq!(
        s.live().unwrap().state_hash(),
        before,
        "a query moves no hash"
    );
    let journal = s.journal().unwrap();
    assert_eq!(journal.entries.len(), entries, "{journal:?}");
    assert!(
        !journal
            .entries
            .iter()
            .any(|e| e.command.starts_with("audio.")),
        "{journal:?}"
    );
}

#[test]
fn while_nobody_plays_the_clock_a_host_hands_over_moves_the_crossfade() {
    let mut s = ambience();
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!(gain(&v, "birds"), 0.0);
    s.advance_debug_wall_time(1.0);
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!(v["time_s"], 1.0);
    assert_eq!(gain(&v, "birds"), 0.5);
    // The weather is read where it stands: the document's while nobody plays.
    run(
        &mut s,
        "environment.set",
        json!({"rain": 1.0, "wind_speed_mps": 12.0}),
    );
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!(
        v["weather"],
        json!({"rain": 1.0, "wind_speed_mps": 12.0, "time_of_day_h": 14.0})
    );
    assert_eq!(target(&v, "rain"), 1.0);
    // A fade that was not asked for in between is where the clock says: two more seconds
    // are the whole of both crossfades.
    s.advance_debug_wall_time(2.0);
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!((gain(&v, "birds"), gain(&v, "rain")), (1.0, 1.0), "{v}");
}

#[test]
fn the_layers_handed_over_change_what_is_reported_and_a_layer_that_stays_keeps_its_fade() {
    let mut s = ambience();
    run(&mut s, "sim.start", json!({}));
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!(gain(&v, "birds"), 0.0);
    step(&mut s, 60);
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!(gain(&v, "birds"), 0.5);
    // Handed over again with the room tone gone and a wind layer come: the birds go on from
    // where they were, the wind starts silent, whatever the weather already lets it.
    let wind: AmbienceLayer = serde_json::from_str(
        r#"{"name": "wind", "files": ["assets/s/amb_wind.wav"],
            "bus": "ambience", "weather": {"wind_speed_mps": [2, 8]}}"#,
    )
    .unwrap();
    let mut again: Vec<AmbienceLayer> = layers().into_iter().filter(|l| l.name != "room").collect();
    again.push(wind);
    s.set_ambience(again);
    step(&mut s, 60);
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!(names_of(&v), ["rain", "birds", "wind"]);
    assert_eq!(gain(&v, "birds"), 1.0, "its crossfade was kept");
    // 3 m/s of wind between 2 and 8: a sixth of the way, and a layer's own bus.
    assert!((target(&v, "wind") - 1.0 / 6.0).abs() < 0.0015, "{v}");
    assert_eq!(layer(&v, "wind")["bus"], "ambience");
    assert_eq!(gain(&v, "wind"), 0.0);
    // Taken away altogether: nothing is reported, and `why` says so.
    s.set_ambience(Vec::new());
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!(v["layers"], json!([]));
    assert!(v["why"].is_string());
}

/// The three layers, the birds with a sound per place: duller in the open, quieter and duller
/// in a street (decision of 2026-12-06).
fn places() -> Vec<AmbienceLayer> {
    let mut out: Vec<AmbienceLayer> = layers()
        .into_iter()
        .filter(|layer| layer.name != "birds")
        .collect();
    out.insert(
        1,
        serde_json::from_str(
            r#"{"name": "birds", "files": ["assets/s/amb_birds.wav"],
                "environment": ["open", "street"], "fade_s": 2,
                "by_environment": {
                    "open": {"lowpass_hz": 8000},
                    "street": {"volume_db": -9, "lowpass_hz": 2500}
                }}"#,
        )
        .unwrap(),
    );
    out
}

/// A session with the layers of [`places`] and a street canyon at the origin.
fn places_session() -> Session {
    let mut s = Session::new(World::new("places", 5));
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 1}),
    );
    s.set_ambience(places());
    run(
        &mut s,
        "entity.add",
        json!({"name": "Canyon", "at": [0, 0], "components": [
            {"type": "audio_zone", "shape": "box", "size": [8, 8], "height_m": 3,
             "environment": "street"}
        ]}),
    );
    s
}

#[test]
fn a_layer_sounds_as_its_place_says_and_the_state_gives_its_volume_and_lowpass_as_they_move() {
    let mut s = places_session();
    run(&mut s, "sim.start", json!({}));
    // The rain layer has no sound per place: its own volume and no low-pass. Asked once
    // outdoors, the birds' sound of the open is on its way, as their share is: the file as
    // it is dulled to the place's 8 kHz over the layer's crossfade.
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!(v["environment"], "open");
    assert_eq!(layer(&v, "rain")["volume_db"], 0.0);
    assert_eq!(layer(&v, "rain")["lowpass_hz"], Value::Null, "{v}");
    assert_eq!(layer(&v, "birds")["lowpass_hz"], Value::Null);
    step(&mut s, 120);
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!(layer(&v, "birds")["volume_db"], 0.0);
    assert_eq!(layer(&v, "birds")["lowpass_hz"], 8000.0);
    // Into the street: quieter and duller, over the layer's crossfade, as the share moves.
    // Halfway, the volume is halfway in decibels and the cutoff halfway in octaves.
    let v = state(&mut s, Some(INSIDE));
    assert_eq!(v["environment"], "street");
    assert_eq!(layer(&v, "birds")["volume_db"], 0.0, "from where it was");
    assert_eq!(layer(&v, "birds")["lowpass_hz"], 8000.0);
    step(&mut s, 60);
    let v = state(&mut s, Some(INSIDE));
    assert_eq!(layer(&v, "birds")["volume_db"], -4.5, "{v}");
    let halfway = layer(&v, "birds")["lowpass_hz"].as_f64().unwrap();
    assert!(
        (halfway - (8000.0 * 2500.0f64).sqrt()).abs() < 1.0,
        "the geometric mean of the two cutoffs, {halfway}"
    );
    step(&mut s, 60);
    let v = state(&mut s, Some(INSIDE));
    assert_eq!(layer(&v, "birds")["volume_db"], -9.0);
    assert_eq!(layer(&v, "birds")["lowpass_hz"], 2500.0);
    assert_eq!(layer(&v, "birds")["fade"], Value::Null);
    assert_eq!(layer(&v, "rain")["lowpass_hz"], Value::Null);
    // Back in the open: the other way, and no low-pass of the place where none is named.
    let _ = state(&mut s, Some(OUTSIDE));
    step(&mut s, 120);
    let v = state(&mut s, Some(OUTSIDE));
    assert_eq!(layer(&v, "birds")["volume_db"], 0.0);
    assert_eq!(layer(&v, "birds")["lowpass_hz"], 8000.0);
    // Nothing of it is the world's.
    let before = s.live().unwrap().state_hash();
    let _ = state(&mut s, Some(INSIDE));
    assert_eq!(s.live().unwrap().state_hash(), before);
}
