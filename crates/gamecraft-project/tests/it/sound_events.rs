//! Sound events in a `pack.json` (`docs/design/sound.md`, *Layers*): a shot, a crack, an
//! impact as layers the window mixes at play time. The first cut's `blast` and `crack`
//! lists stay valid as a one-layer shorthand.

// Test code: clippy.toml allows these inside `#[test]` functions only, not in the helpers of
// an integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_project::{
    DEFAULT_LAYER_BUS, FirstPerson, LayerFile, LevelFrom, Manifest, SoundEvent,
};

/// A game's real draft of its sound events, as it handed it to the engine: eight events,
/// 42 layers, 181 files. The only change from the file the game wrote is the folder of the
/// samples: a pack's files live under its `assets/`.
const DRAFT: &str = include_str!("../common/game-events.json");

fn pack(sounds: &str) -> String {
    format!(r#"{{"id": "range", "worlds": ["w"], "sounds": {sounds}}}"#)
}

#[test]
fn the_draft_of_a_game_loads_as_it_is() {
    let m = Manifest::parse(&pack(&format!(r#"{{"events": {DRAFT}}}"#)), "pack.json").unwrap();
    let events = &m.sounds.events;
    assert_eq!(events.len(), 8, "{:?}", events.keys());
    let shot: &SoundEvent = &events["rifle.shot"];
    assert!((shot.loudness_db - 164.125).abs() < 1e-3);
    assert_eq!(
        shot.environment_from_shooter_beyond_m,
        Some(150.0),
        "the draft says it"
    );
    assert_eq!(shot.level_law, None, "the law is the distance's by default");
    assert_eq!(shot.layers.len(), 23, "the draft's 23 layers");
    let close = shot.layers.iter().find(|l| l.name == "body_close").unwrap();
    assert_eq!(close.distance_m, Some([0.0, 0.0, 15.0, 80.0]));
    assert_eq!(close.files.len(), 10);
    assert!(
        matches!(close.files[0], LayerFile::Path(ref p) if p == "assets/sounds/wav/m4_body_close_a.wav")
    );
    assert_eq!(close.pitch_var, Some(0.03));
    assert_eq!(close.gain_var_db, Some(1.5));
    let mech = shot.layers.iter().find(|l| l.name == "mech").unwrap();
    assert!((mech.balance_db + 8.93).abs() < 1e-9);
    assert_eq!(mech.lowpass_beyond_m, Some(15.0));
    let fp = shot.layers.iter().find(|l| l.name == "fp").unwrap();
    assert_eq!(fp.first_person, Some(FirstPerson::Only));
    let er = shot.layers.iter().find(|l| l.name == "er_street").unwrap();
    assert_eq!(
        er.environment.as_deref(),
        Some(["street".to_owned(), "houses".to_owned()].as_slice())
    );
    let crack: &SoundEvent = &events["crack.5.56"];
    assert_eq!(crack.layers.len(), 13);
    let veryclose = crack
        .layers
        .iter()
        .find(|l| l.name == "crack_veryclose")
        .unwrap();
    assert_eq!(veryclose.miss_m, Some([0.0, 0.0, 10.0, 15.0]));
    assert_eq!(veryclose.distance_m, None);
    let snap = crack.layers.iter().find(|l| l.name == "air_snap").unwrap();
    assert_eq!(snap.chance, Some(0.6));
    assert_eq!(snap.gain_var_db, Some(8.0));
    for name in [
        "impact.concrete",
        "impact.dirt",
        "impact.metal",
        "impact.glass",
        "impact.body",
    ] {
        let event = events.get(name).unwrap_or_else(|| panic!("{name}"));
        assert_eq!(event.layers.len(), 1, "{name}");
        assert_eq!(
            event.layers[0].distance_m,
            Some([0.0, 0.0, 50.0, 60.0]),
            "{name}"
        );
    }
    let flyby = &events["flyby"];
    assert_eq!(flyby.layers.len(), 1);
    assert_eq!(flyby.layers[0].distance_m, Some([0.0, 0.0, 150.0, 180.0]));
    assert!((flyby.loudness_db - 169.21).abs() < 1e-9);
    // Every file once, sorted, among the pack's paths; and written back, read the same.
    assert_eq!(m.sounds.paths().len(), 165, "{:?}", m.sounds.paths().len());
    let text = m.to_text().unwrap();
    assert!(text.contains("\"events\""), "{text}");
    assert!(text.contains("\"miss_m\""), "{text}");
    assert!(text.contains("\"chance\": 0.6"), "{text}");
    assert!(text.contains("\"first_person\": \"only\""), "{text}");
    let again = Manifest::parse(&text, "pack.json").unwrap();
    assert_eq!(again, m);
}

#[test]
fn a_file_may_carry_its_own_gain_and_a_pack_a_table_and_the_owns_wins() {
    let m = Manifest::parse(
        &pack(
            r#"{
      "file_gain_db": {"assets/s/a.wav": 0.25, "assets/s/b.wav": -0.5},
      "events": {
        "shot": {"loudness_db": 160.0, "crack_event": "crack", "level_law": {"exponent": 1.2},
          "layers": [
            {"name": "body", "files": ["assets/s/a.wav",
                                       {"file": "assets/s/b.wav", "gain_db": -0.75}],
             "balance_db": -3.0, "distance_m": [0, 10, 500, 1000], "design_m": 30.0,
             "environment": ["open"], "stereo_spread": 0.35},
            {"name": "fp", "files": [{"file": "assets/s/c.wav", "gain_db": 2.0}],
             "first_person": "never", "chance": 0.5, "lowpass_beyond_m": 4.0, "bus": "voice"}
          ]},
        "crack": {"loudness_db": 150.7, "level_law": {"from": "miss", "exponent": 0.75},
          "layers": [{"name": "snap", "files": ["assets/s/d.wav"], "miss_m": [0, 0, 10, 15]}]}
      }}"#,
        ),
        "pack.json",
    )
    .unwrap();
    let shot = &m.sounds.events["shot"];
    assert_eq!(shot.crack_event.as_deref(), Some("crack"));
    assert_eq!(shot.level_law.as_ref().map(|l| l.exponent), Some(Some(1.2)));
    assert_eq!(
        shot.level_law.as_ref().map(|l| l.from),
        Some(LevelFrom::Distance)
    );
    assert_eq!(
        shot.environment_from_shooter_beyond_m, None,
        "the default, 150"
    );
    assert_eq!(shot.layers[0].design_m, Some(30.0));
    assert_eq!(shot.layers[0].stereo_spread, Some(0.35));
    assert!(
        matches!(&shot.layers[0].files[1], LayerFile::WithGain { file, gain_db } if file == "assets/s/b.wav" && *gain_db == -0.75)
    );
    assert_eq!(shot.layers[1].first_person, Some(FirstPerson::Never));
    assert_eq!(shot.layers[1].bus_or_default(), "voice");
    assert_eq!(shot.layers[0].bus_or_default(), DEFAULT_LAYER_BUS);
    assert_eq!(shot.layers[0].bus, None, "the default writes nothing");
    assert!(m.to_text().unwrap().contains("\"bus\": \"voice\""));
    let crack = &m.sounds.events["crack"];
    assert_eq!(
        crack.level_law.as_ref().map(|l| l.from),
        Some(LevelFrom::Miss)
    );
    // The pack without events writes no key; with only a table and no file it names, nothing.
    let bare = Manifest::parse(&pack(r#"{"step": "assets/s/step.wav"}"#), "pack.json").unwrap();
    assert!(!bare.to_text().unwrap().contains("events"));
}

#[test]
fn what_is_wrong_with_an_event_is_refused_naming_the_field() {
    for (bad, needle) in [
        (
            r#"{"events": {"shot": {"layers": [{"name": "a", "files": ["assets/s/a.wav"]}]}}}"#,
            "missing field `loudness_db`",
        ),
        (
            r#"{"events": {"shot": {"loudness_db": 300.0, "layers": [{"name": "a", "files": ["assets/s/a.wav"]}]}}}"#,
            "sounds.events.shot.loudness_db",
        ),
        (
            r#"{"events": {"shot": {"loudness_db": 160.0, "layers": []}}}"#,
            "sounds.events.shot.layers",
        ),
        (
            r#"{"events": {"shot": {"loudness_db": 160.0, "layers": [{"name": "a", "files": []}]}}}"#,
            "sounds.events.shot.layers[0].files",
        ),
        (
            r#"{"events": {"shot": {"loudness_db": 160.0, "layers": [{"name": "a", "files": ["assets/s/a.mp3"]}]}}}"#,
            "sounds.events.shot.layers[0].files[0]",
        ),
        (
            r#"{"events": {"shot": {"loudness_db": 160.0, "layers": [{"name": "a", "files": ["wav/a.wav"]}]}}}"#,
            "sounds.events.shot.layers[0].files[0]",
        ),
        (
            r#"{"events": {"shot": {"loudness_db": 160.0, "layers": [{"name": "a", "files": [{"file": "assets/s/a.wav", "gain_db": 70.0}]}]}}}"#,
            "sounds.events.shot.layers[0].files[0].gain_db",
        ),
        (
            r#"{"events": {"shot": {"loudness_db": 160.0, "layers": [{"name": "a", "files": ["assets/s/a.wav"], "distance_m": [10, 0, 15, 80]}]}}}"#,
            "sounds.events.shot.layers[0].distance_m",
        ),
        (
            r#"{"events": {"shot": {"loudness_db": 160.0, "layers": [{"name": "a", "files": ["assets/s/a.wav"], "distance_m": [0, 0, 15], "miss_m": [0, 0, 1, 2]}]}}}"#,
            "invalid length 3, expected an array of length 4",
        ),
        (
            r#"{"events": {"shot": {"loudness_db": 160.0, "layers": [{"name": "a", "files": ["assets/s/a.wav"], "distance_m": [0, 0, 1, 2], "miss_m": [0, 0, 1, 2]}]}}}"#,
            "sounds.events.shot.layers[0].miss_m",
        ),
        (
            r#"{"events": {"shot": {"loudness_db": 160.0, "layers": [{"name": "a", "files": ["assets/s/a.wav"], "first_person": "maybe"}]}}}"#,
            "unknown variant `maybe`, expected `only` or `never`",
        ),
        (
            r#"{"events": {"shot": {"loudness_db": 160.0, "layers": [{"name": "a", "files": ["assets/s/a.wav"], "chance": 1.5}]}}}"#,
            "sounds.events.shot.layers[0].chance",
        ),
        (
            r#"{"events": {"shot": {"loudness_db": 160.0, "layers": [{"name": "a", "files": ["assets/s/a.wav"], "bus": "my bus"}]}}}"#,
            "sounds.events.shot.layers[0].bus",
        ),
        (
            r#"{"events": {"shot": {"loudness_db": 160.0, "layers": [{"name": "a", "files": ["assets/s/a.wav"], "stereo_spread": -0.1}]}}}"#,
            "sounds.events.shot.layers[0].stereo_spread",
        ),
        (
            r#"{"events": {"shot": {"loudness_db": 160.0, "layers": [{"name": "a", "files": ["assets/s/a.wav"], "pitch_var": 0.9}]}}}"#,
            "sounds.events.shot.layers[0].pitch_var",
        ),
        (
            r#"{"events": {"shot": {"loudness_db": 160.0, "layers": [{"name": "a", "files": ["assets/s/a.wav"], "design_m": -1.0}]}}}"#,
            "sounds.events.shot.layers[0].design_m",
        ),
        (
            r#"{"events": {"shot": {"loudness_db": 160.0, "layers": [{"name": "a", "files": ["assets/s/a.wav"], "environment": []}]}}}"#,
            "sounds.events.shot.layers[0].environment",
        ),
        (
            r#"{"events": {"shot": {"loudness_db": 160.0, "crack_event": "crack.5.56", "layers": [{"name": "a", "files": ["assets/s/a.wav"]}]}}}"#,
            "sounds.events.shot.crack_event",
        ),
        (
            r#"{"events": {"shot": {"loudness_db": 160.0, "environment_from_shooter_beyond_m": -1.0, "layers": [{"name": "a", "files": ["assets/s/a.wav"]}]}}}"#,
            "sounds.events.shot.environment_from_shooter_beyond_m",
        ),
        (
            r#"{"events": {"shot": {"loudness_db": 160.0, "level_law": {"exponent": 0.0}, "layers": [{"name": "a", "files": ["assets/s/a.wav"]}]}}}"#,
            "sounds.events.shot.level_law.exponent",
        ),
        (
            r#"{"events": {"shot": {"loudness_db": 160.0, "level_law": {"from": "range"}, "layers": [{"name": "a", "files": ["assets/s/a.wav"]}]}}}"#,
            "unknown variant `range`, expected `distance` or `miss`",
        ),
        (
            r#"{"events": {"shot": {"loudness_db": 160.0, "layers": [{"name": "a", "files": ["assets/s/a.wav"]}, {"name": "a", "files": ["assets/s/b.wav"]}]}}}"#,
            "sounds.events.shot.layers[1].name",
        ),
        (
            r#"{"events": {"shot": {"loudness_db": 160.0, "layers": [{"name": "a b", "files": ["assets/s/a.wav"]}]}}}"#,
            "sounds.events.shot.layers[0].name",
        ),
        (
            r#"{"file_gain_db": {"sounds/a.wav": 1.0}}"#,
            "sounds.file_gain_db",
        ),
        (
            r#"{"file_gain_db": {"assets/s/a.wav": 99.0}}"#,
            "sounds.file_gain_db",
        ),
        (
            r#"{"events": [], "blast": []}"#,
            "invalid type: sequence, expected a map",
        ),
    ] {
        let text = format!(r#"{{"id": "tiny", "worlds": ["w"], "sounds": {bad}}}"#);
        let e = Manifest::parse(&text, "pack.json").unwrap_err().to_string();
        assert!(e.contains(needle), "{needle}: {e}");
        assert!(e.contains("pack.json"), "{e}");
    }
    // An unknown key is refused as the manifest refuses its own, with the hint.
    let e = Manifest::parse(
        &pack(r#"{"events": {"shot": {"loudness": 160.0, "layers": [{"name": "a", "files": ["assets/s/a.wav"]}]}}}"#),
        "pack.json",
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("unknown field `loudness`"), "{e}");
    assert!(e.contains("newer engine"), "{e}");
}

#[test]
fn most_layers_files_and_events() {
    let layer = r#"{"name": "L", "files": ["assets/s/a.wav"]}"#;
    // The names differ, so the cap is what is refused.
    let many: Vec<String> = (0..33)
        .map(|i| format!(r#"{{"name": "L{i}", "files": ["assets/s/a.wav"]}}"#))
        .collect();
    let text = pack(&format!(
        r#"{{"events": {{"shot": {{"loudness_db": 160.0, "layers": [{}]}}}}}}"#,
        many.join(",")
    ));
    let e = Manifest::parse(&text, "pack.json").unwrap_err().to_string();
    assert!(e.contains("more than 32 layers"), "{e}");
    let files: Vec<String> = (0..17).map(|i| format!("\"assets/s/{i}.wav\"")).collect();
    let text = pack(&format!(
        r#"{{"events": {{"shot": {{"loudness_db": 160.0, "layers": [{{"name": "L", "files": [{}]}}]}}}}}}"#,
        files.join(",")
    ));
    let e = Manifest::parse(&text, "pack.json").unwrap_err().to_string();
    assert!(e.contains("more than 16 files"), "{e}");
    let events: Vec<String> = (0..129)
        .map(|i| format!("\"e{i}\": {{\"loudness_db\": 160.0, \"layers\": [{layer}]}}"))
        .collect();
    let text = pack(&format!(r#"{{"events": {{{}}}}}"#, events.join(",")));
    let e = Manifest::parse(&text, "pack.json").unwrap_err().to_string();
    assert!(e.contains("more than 128 events"), "{e}");
}
