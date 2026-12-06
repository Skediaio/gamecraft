//! The clock through commands: `environment.set` with the date, the place and the time zone;
//! `clock.set` on the document and while playing; the `clock` of `sim.state`; the moon and the
//! stars in `world.inspect`; the journal replays a clock change to the same hash; and a
//! document of before the clock keeps its text and its hash.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{example, playing, refuse};
use gamecraft_engine::Session;
use gamecraft_world::World;
use serde_json::{Value, json};

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// The document of a small world as it was written before `environment.exposure` existed, and
/// so before the clock: nothing of the clock may be written into it.
const BEFORE_THE_CLOCK: &str = r#"{"gamecraft": 1, "name": "Before", "seed": 3,
  "terrain": {"size_m": 128.0, "cell_m": 2.0, "source": {"kind": "flat", "height_m": 2.0}},
  "environment": {"time_of_day_h": 9.5, "cloud_cover": 0.7},
  "next_entity_id": 3, "entities": [
    {"id": 1, "name": "Walker", "position": [0.0, 2.0, 0.0], "rotation_y_deg": 90.0, "scale": 1.0,
     "components": [{"type": "character"}]},
    {"id": 2, "name": "Crate", "position": [4.0, 2.0, -3.0], "rotation_y_deg": 0.0, "scale": 1.0,
     "components": [{"type": "shape", "kind": "box", "size": [1.0, 1.0, 1.0], "color": [0.6, 0.5, 0.4], "solid": true}]}
  ]}"#;

#[test]
fn environment_set_takes_the_date_the_place_and_the_rate() {
    let mut s = example();
    let r = run(
        &mut s,
        "environment.set",
        json!({"date": "2004-11-08", "time_of_day_h": 22, "latitude_deg": 33.35, "longitude_deg": 43.78,
                "utc_offset_h": 3, "time_scale": 60}),
    );
    let env = &s.document().environment;
    assert_eq!(env.date.map(|d| d.to_text()), Some("2004-11-08".into()));
    assert_eq!(env.longitude_deg, 43.78);
    assert_eq!(env.utc_offset_h, 3.0);
    assert_eq!(env.time_scale, 60.0);
    // The date says the day, and the document says what the date gives.
    assert_eq!(env.day_of_year, 313);
    assert_eq!(r["environment"]["date"], json!("2004-11-08"));
    assert_eq!(r["environment"]["longitude_deg"], json!(43.78));
    assert_eq!(r["environment"]["utc_offset_h"], json!(3.0));
    assert_eq!(r["environment"]["time_scale"], json!(60.0));
    assert_eq!(r["environment"]["day_of_year"], json!(313));
    let text = s.document().to_json().unwrap();
    for part in [
        "\"date\": \"2004-11-08\"",
        "\"longitude_deg\": 43.78",
        "\"utc_offset_h\": 3.0",
        "\"time_scale\": 60.0",
    ] {
        assert!(text.contains(part), "{part} is not in {text}");
    }
    // The sun is that of the night of 8 November 2004 at 22:00 at a site at 33.35 N, 43.78 E, the
    // moon a waning crescent below the horizon (the world's own numbers are tested in
    // gamecraft-world).
    assert!(r["sun"]["elevation_deg"].as_f64().unwrap() < -60.0, "{r}");
    assert!(!r["moon"]["waxing"].as_bool().unwrap(), "{r}");
    assert!(
        (0.1..0.2).contains(&r["moon"]["illuminated"].as_f64().unwrap()),
        "{r}"
    );
    assert!(
        (0.0..360.0).contains(&r["sidereal_deg"].as_f64().unwrap()),
        "{r}"
    );

    // The date wins over the day of the year given with it.
    let r = run(
        &mut s,
        "environment.set",
        json!({"date": "2004-11-08", "day_of_year": 172}),
    );
    assert_eq!(r["environment"]["day_of_year"], json!(313));
    assert_eq!(s.document().environment.day_of_year, 313);

    // The second call changed nothing (the date already said the day), so it is no undo step:
    // one undo is back to the world as it was, and a redo to the first setting.
    assert_eq!(common::undo_depth(&s), 1);
    s.undo().unwrap();
    let env = &s.document().environment;
    assert_eq!(
        (env.date, env.day_of_year, env.longitude_deg, env.time_scale),
        (None, 172, 0.0, 1.0)
    );
    assert_eq!(env.time_of_day_h, 14.0);
    let text = s.document().to_json().unwrap();
    assert!(
        !text.contains("\"date\"") && !text.contains("time_scale") && !text.contains("utc_offset"),
        "{text}"
    );
    s.redo().unwrap();
    let env = &s.document().environment;
    assert_eq!(env.date.map(|d| d.to_text()), Some("2004-11-08".into()));
    assert_eq!(env.time_scale, 60.0);

    // Null clears the date; the rest stays.
    let r = run(&mut s, "environment.set", json!({"date": null}));
    assert_eq!(r["environment"]["date"], Value::Null);
    assert_eq!(s.document().environment.date, None);
    assert_eq!(s.document().environment.time_scale, 60.0);
    assert!(!s.document().to_json().unwrap().contains("\"date\""));
    // Without a date the clock still runs at sixty times real time, so the moon and the stars
    // are those of day 313 of the nominal year 2000: the answer has them.
    assert!(r["moon"]["illuminated"].is_number() && r["sidereal_deg"].is_number());
}

#[test]
fn environment_set_refuses_what_is_not_a_date_a_place_or_a_rate() {
    let mut s = example();
    refuse(
        &mut s,
        "environment.set",
        json!({"date": "2004-13-01"}),
        &["`date`", "2004-13-01", "YYYY-MM-DD"],
    );
    refuse(
        &mut s,
        "environment.set",
        json!({"date": "2003-02-29"}),
        &["`date`", "2003-02-29"],
    );
    refuse(
        &mut s,
        "environment.set",
        json!({"date": 20041108}),
        &["`date` must be string"],
    );
    refuse(
        &mut s,
        "environment.set",
        json!({"longitude_deg": 181}),
        &["environment.longitude_deg", "-180 to 180"],
    );
    refuse(
        &mut s,
        "environment.set",
        json!({"utc_offset_h": 15}),
        &["environment.utc_offset_h", "-12 to 14"],
    );
    refuse(
        &mut s,
        "environment.set",
        json!({"time_scale": -1}),
        &["environment.time_scale", "0 to 3600"],
    );
    refuse(
        &mut s,
        "environment.set",
        json!({"time_scale": 3601}),
        &["environment.time_scale"],
    );
    refuse(
        &mut s,
        "environment.set",
        json!({"timescale": 2}),
        &["did you mean `time_scale`"],
    );
}

#[test]
fn a_world_from_before_the_clock_keeps_its_text_and_hash() {
    // The text is 1367 bytes and `sim.start` answers the hash the engine gave before the
    // clock existed (the same numbers the test of the exposure pins).
    let mut s = Session::new(World::from_json(BEFORE_THE_CLOCK).unwrap());
    assert_eq!(s.document().environment.date, None);
    assert_eq!(s.document().environment.time_scale, 1.0);
    let text = s.document().to_json().unwrap();
    assert_eq!(text.len(), 1367, "{text}");
    for key in [
        "date",
        "longitude_deg",
        "utc_offset_h",
        "time_scale",
        "clock",
    ] {
        assert!(!text.contains(key), "{key} in {text}");
    }
    let started = run(&mut s, "sim.start", json!({}));
    assert_eq!(started["hash"], json!("3469116009742758"));
    run(&mut s, "sim.step", json!({"seconds": 5}));
    // The time stands still while it plays, and an hour later the hash is the one the ticks
    // alone give: nothing of a clock is in it.
    assert_eq!(s.current_world().environment.time_of_day_h, 9.5);
    let hash = run(&mut s, "sim.state", json!({}))["hash"].clone();
    let mut plain = Session::new(World::from_json(BEFORE_THE_CLOCK).unwrap());
    run(&mut plain, "sim.start", json!({}));
    run(&mut plain, "sim.step", json!({"seconds": 5}));
    assert_eq!(run(&mut plain, "sim.state", json!({}))["hash"], hash);
}

#[test]
fn clock_set_changes_the_time_of_the_document() {
    let mut s = example();
    let r = run(&mut s, "clock.set", json!({"time_of_day_h": 22}));
    assert_eq!(
        r["clock"],
        json!({"date": null, "time_of_day_h": 22.0, "time_scale": 1.0})
    );
    assert_eq!(s.document().environment.time_of_day_h, 22.0);
    assert!(r["sun"]["azimuth_deg"].is_number());
    assert!(r["moon"]["illuminated"].is_number());
    assert!(r["sidereal_deg"].is_number());

    let r = run(
        &mut s,
        "clock.set",
        json!({"date": "2004-11-08", "time_scale": 60}),
    );
    assert_eq!(
        r["clock"],
        json!({"date": "2004-11-08", "time_of_day_h": 22.0, "time_scale": 60.0})
    );
    let env = &s.document().environment;
    assert_eq!(env.date.map(|d| d.to_text()), Some("2004-11-08".into()));
    assert_eq!(env.day_of_year, 313);
    assert_eq!(env.time_scale, 60.0);
    assert_eq!(env.wind_speed_mps, 3.0, "the weather is not the clock's");
    let text = s.document().to_json().unwrap();
    assert!(text.contains("\"date\": \"2004-11-08\"") && text.contains("\"time_scale\": 60.0"));

    // A frozen clock is a clock.
    let r = run(&mut s, "clock.set", json!({"time_scale": 0}));
    assert_eq!(r["clock"]["time_scale"], json!(0.0));
    // Each call is one undo step.
    assert_eq!(common::undo_depth(&s), 3);
    s.undo().unwrap();
    assert_eq!(s.document().environment.time_scale, 60.0);

    // Refused: a time that does not exist, a date that does not exist, a rate out of range,
    // and nothing to set.
    refuse(
        &mut s,
        "clock.set",
        json!({"time_of_day_h": 24}),
        &["environment.time_of_day_h", "below 24"],
    );
    refuse(
        &mut s,
        "clock.set",
        json!({"date": "2004-02-30"}),
        &["`date`", "2004-02-30"],
    );
    refuse(
        &mut s,
        "clock.set",
        json!({"time_scale": -0.5}),
        &["environment.time_scale", "0 to 3600"],
    );
    refuse(
        &mut s,
        "clock.set",
        json!({}),
        &["give at least one of `date`, `time_of_day_h` and `time_scale`"],
    );
    refuse(
        &mut s,
        "clock.set",
        json!({"longitude_deg": 4.35}),
        &[
            "unknown parameter `longitude_deg`",
            "date, time_of_day_h, time_scale",
        ],
    );
}

#[test]
fn clock_set_while_playing_moves_the_clock_and_it_runs_on() {
    let mut s = playing();
    // The example world has no date: its clock does not run and `sim.state` says so.
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(
        state["clock"],
        json!({"date": null, "time_of_day_h": 14.0, "time_scale": 1.0})
    );
    run(&mut s, "sim.step", json!({"seconds": 1}));
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["clock"]["time_of_day_h"],
        json!(14.0)
    );

    // A date starts the clock: the document waits for `keep`.
    run(&mut s, "environment.set", json!({"date": "2004-11-08"}));
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(
        state["clock"],
        json!({"date": "2004-11-08", "time_of_day_h": 14.0, "time_scale": 1.0})
    );
    assert_eq!(s.document().environment.date, None);
    run(&mut s, "sim.step", json!({"seconds": 1}));
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["clock"]["time_of_day_h"],
        json!(14.0 + 1.0 / 3600.0)
    );

    // The game master sets the time: the clock runs on from there.
    run(&mut s, "clock.set", json!({"time_of_day_h": 22}));
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(state["clock"]["time_of_day_h"], json!(22.0));
    assert_eq!(s.document().environment.time_of_day_h, 14.0);
    run(&mut s, "sim.step", json!({"seconds": 1}));
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["clock"]["time_of_day_h"],
        json!(22.0 + 1.0 / 3600.0)
    );

    // Sixty times real time: two minutes of play are two hours, and midnight rolls the date.
    run(&mut s, "clock.set", json!({"time_scale": 60}));
    run(&mut s, "sim.step", json!({"seconds": 120}));
    let state = run(&mut s, "sim.state", json!({}));
    assert_eq!(
        state["clock"],
        json!({"date": "2004-11-09", "time_of_day_h": 1.0 / 3600.0, "time_scale": 60.0})
    );
    let inspect = run(&mut s, "world.inspect", json!({"entities": false}));
    assert_eq!(inspect["environment"]["date"], json!("2004-11-09"));
    assert_eq!(inspect["environment"]["day_of_year"], json!(314));
    assert_eq!(inspect["tick"], json!(7380));

    // Frozen: the ticks go on, the time does not.
    run(&mut s, "clock.set", json!({"time_scale": 0}));
    run(&mut s, "sim.step", json!({"seconds": 5}));
    assert_eq!(
        run(&mut s, "sim.state", json!({}))["clock"]["time_of_day_h"],
        json!(1.0 / 3600.0)
    );

    // Keeping the running world makes its time the document's.
    run(&mut s, "sim.stop", json!({"keep": true}));
    let env = &s.document().environment;
    assert_eq!(env.date.map(|d| d.to_text()), Some("2004-11-09".into()));
    assert_eq!(env.time_of_day_h, 1.0 / 3600.0);
    assert_eq!(env.time_scale, 0.0);
    assert_eq!(env.day_of_year, 314);
    assert_eq!(s.document().validate(), Ok(()));
}

#[test]
fn world_inspect_gives_the_moon_and_the_sidereal_time() {
    let mut s = example();
    let r = run(&mut s, "world.inspect", json!({"entities": false}));
    let moon = &r["moon"];
    for key in [
        "azimuth_deg",
        "elevation_deg",
        "direction",
        "above_horizon",
        "illuminated",
        "waxing",
        "phase_angle_deg",
    ] {
        assert!(moon.get(key).is_some(), "the moon lacks {key}: {moon}");
    }
    assert!(moon["direction"].as_array().unwrap().len() == 3);
    assert!(moon["above_horizon"].is_boolean() && moon["waxing"].is_boolean());
    let lit = moon["illuminated"].as_f64().unwrap();
    assert!((0.0..=1.0).contains(&lit));
    assert!((0.0..=180.0).contains(&moon["phase_angle_deg"].as_f64().unwrap()));
    let sidereal = r["sidereal_deg"].as_f64().unwrap();
    assert!((0.0..360.0).contains(&sidereal));
    // The example world is at 14:00 of day 172 without a date: the sun is the old one, and
    // the moon is there.
    assert!(r["sun"]["azimuth_deg"].is_number());
    assert!(
        r.get("clock").is_none(),
        "the clock is `sim.state`'s while playing"
    );
}

#[test]
fn the_journal_replays_a_clock_change_to_the_same_hash() {
    let mut s = playing();
    run(&mut s, "environment.set", json!({"date": "2004-11-08"}));
    run(&mut s, "sim.step", json!({"seconds": 10}));
    run(
        &mut s,
        "clock.set",
        json!({"time_of_day_h": 22, "time_scale": 60}),
    );
    run(&mut s, "sim.step", json!({"seconds": 10}));
    run(&mut s, "clock.set", json!({"date": "2004-12-31"}));
    run(&mut s, "sim.step", json!({"seconds": 60}));
    let journal = s.journal().expect("a journal while playing").clone();
    let commands: Vec<&str> = journal.entries.iter().map(|e| e.command.as_str()).collect();
    assert_eq!(
        commands,
        [
            "environment.set",
            "sim.step",
            "clock.set",
            "sim.step",
            "clock.set",
            "sim.step"
        ]
    );
    let state = run(&mut s, "sim.state", json!({}));
    // Sixty times real time: 10 s then 60 s of play from 22:00 is 23:10, on 31 December.
    assert_eq!(state["clock"]["date"], json!("2004-12-31"));
    assert_eq!(state["clock"]["time_of_day_h"], json!(23.0 + 10.0 / 60.0));
    let replay = journal.replay(None).unwrap();
    assert_eq!(replay.divergence, None);
    assert_eq!(replay.hashes_checked, journal.entries.len() + 1);
    assert_eq!(replay.hash, state["hash"].as_str().unwrap());
}

#[test]
fn a_running_clock_moves_the_hash_and_a_world_without_one_hashes_as_before() {
    // Two plays of the example world with a date that differ only in their clock give other
    // hashes; the same play twice gives the same.
    let mut a = example();
    let mut b = example();
    for s in [&mut a, &mut b] {
        run(s, "environment.set", json!({"date": "2004-11-08"}));
        run(s, "sim.start", json!({}));
    }
    run(&mut a, "sim.step", json!({"seconds": 2}));
    run(&mut b, "sim.step", json!({"seconds": 2}));
    let hash = run(&mut a, "sim.state", json!({}))["hash"].clone();
    assert_eq!(run(&mut b, "sim.state", json!({}))["hash"], hash);
    run(&mut a, "clock.set", json!({"time_of_day_h": 14.0}));
    let set_back = run(&mut a, "sim.state", json!({}))["hash"].clone();
    assert_ne!(set_back, hash, "the running clock is in the hash");
}

#[test]
fn environment_set_takes_whether_the_night_is_dark_and_null_follows_the_clock() {
    let mut s = example();
    // The example world has no clock: its nights are not dark until it says so.
    assert_eq!(s.document().environment.dark_night, None);
    let r = run(&mut s, "environment.set", json!({"dark_night": true}));
    assert_eq!(s.document().environment.dark_night, Some(true));
    assert_eq!(r["environment"]["dark_night"], json!(true));
    let text = s.document().to_json().unwrap();
    assert!(text.contains("\"dark_night\": true"), "{text}");
    // The word travels with the document.
    let back = World::from_json(&text).unwrap();
    assert_eq!(back.environment.dark_night, Some(true));
    // null takes the word back: the clock decides, and nothing is written.
    let r = run(&mut s, "environment.set", json!({"dark_night": null}));
    assert_eq!(s.document().environment.dark_night, None);
    assert_eq!(r["environment"]["dark_night"], Value::Null);
    assert!(!s.document().to_json().unwrap().contains("dark_night"));
    // On a running world too, as every environment field: the running world has it at once.
    let mut p = playing();
    run(
        &mut p,
        "environment.set",
        json!({"date": "2004-10-28", "dark_night": false}),
    );
    assert_eq!(p.current_world().environment.dark_night, Some(false));
    // Not a boolean: refused, naming the parameter, and nothing else changes.
    refuse(
        &mut s,
        "environment.set",
        json!({"dark_night": "yes"}),
        &["`dark_night` must be boolean", "yes"],
    );
    // The command says what it takes.
    let spec = s
        .specs()
        .into_iter()
        .find(|c| c.name == "environment.set")
        .expect("environment.set is a command");
    assert!(
        spec.params.iter().any(|p| p.name == "dark_night"),
        "{spec:?}"
    );
}

#[test]
fn environment_set_takes_a_ground_albedo_and_null_clears_it() {
    let mut s = example();
    assert_eq!(s.document().environment.ground_albedo, None);
    let r = run(
        &mut s,
        "environment.set",
        json!({"ground_albedo": [0.45, 0.36, 0.25]}),
    );
    assert_eq!(
        s.document().environment.ground_albedo,
        Some([0.45, 0.36, 0.25])
    );
    assert_eq!(r["environment"]["ground_albedo"], json!([0.45, 0.36, 0.25]));
    let text = s.document().to_json().unwrap();
    let back = World::from_json(&text).unwrap();
    assert_eq!(back.environment.ground_albedo, Some([0.45, 0.36, 0.25]));
    // On a running world too: it has the albedo at once.
    let mut p = playing();
    run(
        &mut p,
        "environment.set",
        json!({"ground_albedo": [0.2, 0.2, 0.2]}),
    );
    assert_eq!(
        p.current_world().environment.ground_albedo,
        Some([0.2, 0.2, 0.2])
    );
    let r = run(&mut s, "environment.set", json!({"ground_albedo": null}));
    assert_eq!(s.document().environment.ground_albedo, None);
    assert_eq!(r["environment"]["ground_albedo"], Value::Null);
    assert!(!s.document().to_json().unwrap().contains("ground_albedo"));
    // Out of range or the wrong shape: refused, naming the parameter, nothing changes.
    refuse(
        &mut s,
        "environment.set",
        json!({"ground_albedo": [0.4, 1.5, 0.2]}),
        &["environment.ground_albedo[1]", "0 to 1"],
    );
    refuse(
        &mut s,
        "environment.set",
        json!({"ground_albedo": [0.4, 0.2]}),
        &["`ground_albedo` must be [r, g, b]"],
    );
    assert_eq!(s.document().environment.ground_albedo, None);
}

#[test]
fn environment_set_takes_a_leaf_fraction_and_null_clears_it() {
    let mut s = example();
    assert_eq!(s.document().environment.leaf_fraction, None);
    let before = s.document().to_json().unwrap();
    let r = run(&mut s, "environment.set", json!({"leaf_fraction": 0.0}));
    assert_eq!(s.document().environment.leaf_fraction, Some(0.0));
    assert_eq!(r["environment"]["leaf_fraction"], json!(0.0));
    let text = s.document().to_json().unwrap();
    assert_ne!(text, before);
    assert!(text.contains("\"leaf_fraction\": 0.0"), "{text}");
    assert_eq!(
        World::from_json(&text).unwrap().environment.leaf_fraction,
        Some(0.0)
    );
    // On a running world too.
    let mut p = playing();
    run(&mut p, "environment.set", json!({"leaf_fraction": 0.25}));
    assert_eq!(p.current_world().environment.leaf_fraction, Some(0.25));
    let r = run(&mut s, "environment.set", json!({"leaf_fraction": null}));
    assert_eq!(s.document().environment.leaf_fraction, None);
    assert_eq!(r["environment"]["leaf_fraction"], Value::Null);
    assert!(!s.document().to_json().unwrap().contains("leaf_fraction"));
    // Out of range or not a number: refused, naming the parameter, nothing changes.
    refuse(
        &mut s,
        "environment.set",
        json!({"leaf_fraction": 1.5}),
        &["environment.leaf_fraction", "0 to 1"],
    );
    refuse(
        &mut s,
        "environment.set",
        json!({"leaf_fraction": -0.5}),
        &["environment.leaf_fraction"],
    );
    refuse(
        &mut s,
        "environment.set",
        json!({"leaf_fraction": "winter"}),
        &["leaf_fraction"],
    );
    assert_eq!(s.document().environment.leaf_fraction, None);
}

#[test]
fn environment_set_takes_a_turbidity_and_null_clears_it() {
    let mut s = example();
    assert_eq!(s.document().environment.turbidity, None);
    let before = s.document().to_json().unwrap();
    let r = run(&mut s, "environment.set", json!({"turbidity": 6.0}));
    assert_eq!(s.document().environment.turbidity, Some(6.0));
    assert_eq!(r["environment"]["turbidity"], json!(6.0));
    let text = s.document().to_json().unwrap();
    assert_ne!(text, before);
    assert_eq!(
        World::from_json(&text).unwrap().environment.turbidity,
        Some(6.0)
    );
    // On a running world too: it has the haze at once.
    let mut p = playing();
    run(&mut p, "environment.set", json!({"turbidity": 9.5}));
    assert_eq!(p.current_world().environment.turbidity, Some(9.5));
    let r = run(&mut s, "environment.set", json!({"turbidity": null}));
    assert_eq!(s.document().environment.turbidity, None);
    assert_eq!(r["environment"]["turbidity"], Value::Null);
    assert!(!s.document().to_json().unwrap().contains("turbidity"));
    // Out of range or not a number: refused, naming the parameter, nothing changes.
    refuse(
        &mut s,
        "environment.set",
        json!({"turbidity": 12.0}),
        &["environment.turbidity", "1.7 to 10"],
    );
    refuse(
        &mut s,
        "environment.set",
        json!({"turbidity": 1.0}),
        &["environment.turbidity"],
    );
    refuse(
        &mut s,
        "environment.set",
        json!({"turbidity": "dusty"}),
        &["turbidity"],
    );
    assert_eq!(s.document().environment.turbidity, None);
}

#[test]
fn environment_set_takes_whether_corners_are_occluded_and_null_follows_the_quality() {
    let mut s = example();
    assert_eq!(s.document().environment.ambient_occlusion, None);
    let r = run(
        &mut s,
        "environment.set",
        json!({"ambient_occlusion": false}),
    );
    assert_eq!(s.document().environment.ambient_occlusion, Some(false));
    assert_eq!(r["environment"]["ambient_occlusion"], json!(false));
    let text = s.document().to_json().unwrap();
    assert_eq!(
        World::from_json(&text)
            .unwrap()
            .environment
            .ambient_occlusion,
        Some(false)
    );
    let r = run(
        &mut s,
        "environment.set",
        json!({"ambient_occlusion": true}),
    );
    assert_eq!(r["environment"]["ambient_occlusion"], json!(true));
    // null takes the quality's word back, and nothing is written.
    let r = run(
        &mut s,
        "environment.set",
        json!({"ambient_occlusion": null}),
    );
    assert_eq!(s.document().environment.ambient_occlusion, None);
    assert_eq!(r["environment"]["ambient_occlusion"], Value::Null);
    assert!(
        !s.document()
            .to_json()
            .unwrap()
            .contains("ambient_occlusion")
    );
    // On a running world too: it has the word at once, and plays on.
    let mut p = playing();
    run(
        &mut p,
        "environment.set",
        json!({"ambient_occlusion": false}),
    );
    assert_eq!(p.current_world().environment.ambient_occlusion, Some(false));
    run(&mut p, "sim.step", json!({"seconds": 2}));
    // Not a boolean: refused, naming the parameter; nothing changes.
    refuse(
        &mut s,
        "environment.set",
        json!({"ambient_occlusion": "on"}),
        &["`ambient_occlusion` must be boolean"],
    );
    assert_eq!(s.document().environment.ambient_occlusion, None);
}
