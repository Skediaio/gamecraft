//! The mixer as data (`mixer.rs`): the buses, the tracks and the ducks of a world's `audio`
//! entry; the file format, the gain law, the fades, and the errors that name the bus.

use super::{EXAMPLE_PRETTY, example_world, full_world};
use crate::{
    Audio, BUILTIN_BUSES, BUS_EFFECTS, BUS_MASTER, BUS_MUSIC, BUS_VOICE, Bus, Duck, Track, World,
    crossfade, fade_db, gain_of_db, mixer::duck_db,
};

fn a_bus(name: &str, parent: Option<&str>, volume_db: f64) -> Bus {
    Bus::named(name, parent, volume_db, false)
}

fn a_track(id: &str, files: &[&str]) -> Track {
    Track {
        id: id.into(),
        files: files.iter().map(|f| f.to_string()).collect(),
        ..Track::default()
    }
}

#[test]
fn a_world_saying_nothing_keeps_its_text_and_has_the_built_in_buses() {
    let world = example_world();
    assert_eq!(world.audio, None);
    let text = world.to_json().unwrap();
    assert_eq!(text, EXAMPLE_PRETTY, "the text is the one it always was");
    assert!(!text.contains("audio"));
    let mixer = Audio::of(&world);
    assert!(mixer.is_empty());
    assert_eq!(BUILTIN_BUSES.len(), 5);
    let names: Vec<String> = mixer.all_buses().into_iter().map(|b| b.name).collect();
    assert_eq!(names, ["master", "effects", "music", "ui", "voice"]);
    for name in BUILTIN_BUSES {
        let bus = mixer.bus(name).unwrap();
        assert!(!bus.muted && bus.volume_db == 0.0, "{name}");
        assert_eq!(mixer.gain_db(name), Some(0.0), "{name}");
        assert!(Audio::is_builtin(name));
    }
    assert_eq!(mixer.bus("effects").unwrap().parent_or_master(), BUS_MASTER);
    assert_eq!(
        mixer.bus("effects").unwrap().parent,
        None,
        "master, the default, is left out"
    );
    assert_eq!(mixer.parent(BUS_MASTER), Some(None));
    assert_eq!(mixer.bus("nope"), None);
    assert_eq!(mixer.gain_db("nope"), None);
    assert_eq!(mixer.chain(BUS_EFFECTS).unwrap(), ["effects", "master"]);
}

#[test]
fn the_stated_defaults_and_the_file_format() {
    let empty: Audio = serde_json::from_str("{}").unwrap();
    assert_eq!(empty, Audio::default());
    assert!(empty.is_empty());
    let bus: Bus = serde_json::from_str(r#"{"name": "ambience"}"#).unwrap();
    assert_eq!(
        (bus.parent.as_deref(), bus.volume_db, bus.muted),
        (None, 0.0, false)
    );
    assert_eq!(bus.parent_or_master(), "master");
    let track: Track =
        serde_json::from_str(r#"{"id": "menu", "files": ["assets/music/menu.ogg"]}"#).unwrap();
    assert_eq!((track.loop_, track.volume_db), (true, 0.0));
    assert_eq!(track.bus_or_music(), BUS_MUSIC);
    for wrong in [
        r#"{"name": "a", "loud": 3}"#,
        r#"{"id": "menu", "files": [], "looped": true}"#,
        r#"{"bus": "music", "under": "voice"}"#,
    ] {
        let parsed: Result<Track, _> = serde_json::from_str(wrong);
        let parsed_bus: Result<Bus, _> = serde_json::from_str(wrong);
        let parsed_duck: Result<Duck, _> = serde_json::from_str(wrong);
        assert!(
            parsed.is_err() && parsed_bus.is_err() && parsed_duck.is_err(),
            "{wrong}"
        );
    }

    let mut world = full_world();
    world.audio = Some(Audio::default());
    assert!(
        !world.to_json().unwrap().contains("\n  \"audio\": {"),
        "empty lists write nothing"
    );

    let duck: Duck = serde_json::from_str(
        r#"{"bus": "music", "under": "voice", "amount_db": -12, "attack_s": 0.1, "release_s": 0.7}"#,
    )
    .unwrap();
    world.audio = Some(Audio {
        buses: vec![
            a_bus("ambience", None, -6.0),
            a_bus("rain", Some("ambience"), 0.0),
        ],
        music: vec![a_track("menu", &["assets/music/menu.ogg"])],
        ducks: vec![duck],
    });
    world.validate().unwrap();
    let text = world.to_json().unwrap();
    // The entry is written last, every list in the order given and every field only where it
    // is not the default (a parent `master`, a volume of 0, a track that loops).
    let at = text.find("\n  \"audio\": {").expect("the entry is written");
    assert!(
        text[at..].ends_with(
            "\n  \"audio\": {
    \"buses\": [
      {
        \"name\": \"ambience\",
        \"volume_db\": -6.0
      },
      {
        \"name\": \"rain\",
        \"parent\": \"ambience\"
      }
    ],
    \"music\": [
      {
        \"id\": \"menu\",
        \"files\": [
          \"assets/music/menu.ogg\"
        ]
      }
    ],
    \"ducks\": [
      {
        \"bus\": \"music\",
        \"under\": \"voice\",
        \"amount_db\": -12.0,
        \"attack_s\": 0.1,
        \"release_s\": 0.7
      }
    ]
  }
}"
        ),
        "{}",
        &text[at..]
    );
    // A duck that does not loop and sits on another bus at another volume, written in full.
    world.audio.as_mut().unwrap().music[0] = Track {
        id: "alarm".into(),
        files: vec!["assets/music/alarm.wav".into()],
        loop_: false,
        volume_db: -4.5,
        bus: Some("ui".into()),
    };
    let text = world.to_json().unwrap();
    assert!(
        text.contains("\"id\": \"alarm\",\n        \"files\": [\n          \"assets/music/alarm.wav\"\n        ],\n        \"loop\": false,\n        \"volume_db\": -4.5,\n        \"bus\": \"ui\""),
        "{text}"
    );
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, world);
}

#[test]
fn a_bus_listed_as_a_built_in_replaces_its_settings() {
    let mut world = full_world();
    let mut quiet = a_bus(BUS_MUSIC, None, -3.0);
    quiet.muted = true;
    world.audio = Some(Audio {
        buses: vec![quiet, a_bus("alarm", Some(BUS_MUSIC), 0.0)],
        ..Audio::default()
    });
    world.validate().unwrap();
    let mixer = Audio::of(&world);
    let music = mixer.bus(BUS_MUSIC).unwrap();
    assert_eq!((music.volume_db, music.muted), (-3.0, true));
    assert_eq!(mixer.gain_db(BUS_MUSIC), Some(f64::NEG_INFINITY));
    assert_eq!(
        mixer.gain_db("alarm"),
        Some(f64::NEG_INFINITY),
        "a muted parent silences what feeds it"
    );
    let names: Vec<String> = mixer.all_buses().into_iter().map(|b| b.name).collect();
    assert_eq!(names.len(), 6, "five built-in, the sixth new");
    assert_eq!(names.last().map(String::as_str), Some("alarm"));
    assert_eq!(mixer.chain("alarm").unwrap(), ["alarm", "music", "master"]);
    // The text writes only what differs from the built-in: the parent `master` is left out.
    assert!(world.to_json().unwrap().contains("\"name\": \"music\","));
}

#[test]
fn the_gain_law_adds_the_chain_and_mute_is_silence() {
    let mut world = full_world();
    world.audio = Some(Audio {
        buses: vec![
            a_bus("parent", None, -6.0),
            a_bus("child", Some("parent"), -6.0),
        ],
        ..Audio::default()
    });
    world.validate().unwrap();
    let mixer = Audio::of(&world);
    assert_eq!(mixer.gain_db("child"), Some(-12.0));
    assert_eq!(mixer.gain_db("parent"), Some(-6.0));
    assert_eq!(mixer.own_db("child"), Some(-6.0));
    use gamecraft_math::Portable;
    assert!((gain_of_db(-12.0) - 10.0.ppowf(-0.6)).abs() < 1e-12);
    assert!((gain_of_db(12.0) - 10.0.ppowf(0.6)).abs() < 1e-12);
    assert!((gain_of_db(-6.0) * gain_of_db(-6.0) - gain_of_db(-12.0)).abs() < 1e-12);
    assert_eq!(gain_of_db(f64::NEG_INFINITY), 0.0);
    assert_eq!(gain_of_db(f64::NAN), 0.0);
    let mut muted = a_bus("parent", None, 0.0);
    muted.muted = true;
    world.audio.as_mut().unwrap().buses[0] = muted;
    world.validate().unwrap();
    assert_eq!(Audio::of(&world).gain_db("child"), Some(f64::NEG_INFINITY));
    assert_eq!(Audio::of(&world).gain_db(BUS_VOICE), Some(0.0));
}

#[test]
fn the_crossfade_is_equal_power_and_a_fade_is_straight_in_decibels() {
    let (out, in_) = crossfade(0.0);
    assert_eq!(
        (out, in_),
        (1.0, 0.0),
        "the start: the old whole, the new nothing"
    );
    let (out, in_) = crossfade(0.5);
    assert!(
        (out - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12,
        "{out}"
    );
    assert!((in_ - out).abs() < 1e-12 && (out * out + in_ * in_ - 1.0).abs() < 1e-12);
    let (out, in_) = crossfade(1.0);
    assert!(
        out.abs() < 1e-12 && (in_ - 1.0).abs() < 1e-12,
        "the end: ({out}, {in_})"
    );
    assert_eq!(crossfade(2.0), crossfade(1.0));
    assert_eq!(crossfade(-1.0), crossfade(0.0));
    assert_eq!(crossfade(f64::NAN), (1.0, 0.0));
    for u in [0.25, 0.75] {
        let (out, in_) = crossfade(u);
        assert!((out * out + in_ * in_ - 1.0).abs() < 1e-12, "{u}");
    }
    assert_eq!(fade_db(0.0, -12.0, 0.0), 0.0);
    assert_eq!(fade_db(0.0, -12.0, 0.5), -6.0);
    assert_eq!(fade_db(0.0, -12.0, 1.0), -12.0);
    assert_eq!(fade_db(-12.0, 0.0, 0.25), -9.0);
    // Silence at an end is the mixer's floor: -80 dB.
    assert_eq!(fade_db(f64::NEG_INFINITY, 0.0, 0.5), -40.0);
    assert_eq!(fade_db(0.0, f64::NEG_INFINITY, 1.0), -80.0);
    assert_eq!(
        fade_db(f64::NEG_INFINITY, f64::NEG_INFINITY, 0.5),
        f64::NEG_INFINITY
    );
    assert_eq!(fade_db(0.0, -12.0, f64::NAN), 0.0);
    assert_eq!(fade_db(0.0, -12.0, 7.0), -12.0);
}

#[test]
fn the_errors_name_the_bus_its_parent_and_the_chain() {
    let check = |buses: Vec<Bus>| {
        let mut world = example_world();
        world.audio = Some(Audio {
            buses,
            ..Audio::default()
        });
        world.validate().unwrap_err().to_string()
    };
    let error = check(vec![a_bus("rain", Some("wether"), 0.0)]);
    assert!(
        error.contains("audio.buses[0].parent is wether; the name of a bus that exists: the buses are master, effects, music, ui, voice"),
        "{error}"
    );
    let error = check(vec![a_bus("a", Some("b"), 0.0), a_bus("b", Some("a"), 0.0)]);
    assert!(
        error.contains(
            "audio.buses[0].parent is b; every chain of parents ends at master within 16 buses, and no bus is its own ancestor (a -> b -> a)"
        ),
        "{error}"
    );
    let error = check(vec![a_bus("self", Some("self"), 0.0)]);
    assert!(error.contains("(self -> self)"), "{error}");
    // Fifteen buses under master is the deepest allowed (sixteen with master counted); one
    // more is too deep.
    let mut deep: Vec<Bus> = Vec::new();
    for i in 0..15usize {
        let name = format!("b{i:02}");
        let parent = i.checked_sub(1).map(|p| format!("b{p:02}"));
        deep.push(Bus::named(&name, parent.as_deref(), 0.0, false));
    }
    let mut world = example_world();
    world.audio = Some(Audio {
        buses: deep.clone(),
        ..Audio::default()
    });
    world
        .validate()
        .expect("fifteen buses under master, sixteen with master counted");
    deep.push(a_bus("one_more", Some("b14"), 0.0));
    let error = check(deep);
    assert!(
        error.contains("audio.buses[15].parent is b14; every chain of parents ends at master within 16 buses, and no bus is its own ancestor (one_more -> b14 -> b13 -> b12 -> b11 -> b10 -> b09 -> b08 -> b07 -> b06 -> b05 -> b04 -> b03 -> b02 -> b01 -> b00 -> master)"),
        "{error}"
    );
    let error = check(vec![a_bus("music", None, 0.0), a_bus("music", None, 0.0)]);
    assert!(
        error.contains("audio.buses[1].name is music; the bus is listed twice"),
        "{error}"
    );
    let error = check(vec![Bus::named(BUS_MASTER, Some("music"), 0.0, false)]);
    assert!(
        error.contains(
            "audio.buses[0].parent is music; master is the top of every chain and has no parent"
        ),
        "{error}"
    );
    let error = check(vec![a_bus("", None, 0.0)]);
    assert!(
        error.contains("audio.buses[0].name is ; a bus's name is 1 to 64"),
        "{error}"
    );
    let error = check(vec![a_bus("bad name", None, 0.0)]);
    assert!(
        error.contains("audio.buses[0].name is bad name;"),
        "{error}"
    );
    let error = check(vec![a_bus("loud", None, 12.5)]);
    assert!(
        error.contains(
            "audio.buses[0].volume_db is 12.5; it must be a finite number from -80 to 12 decibels"
        ),
        "{error}"
    );
    let error = check(vec![a_bus("nan", None, f64::NAN)]);
    assert!(error.contains("audio.buses[0].volume_db is NaN"), "{error}");
    let error = check(vec![a_bus("a", Some("../b"), 0.0)]);
    assert!(
        error.contains("audio.buses[0].parent is ../b; a bus's name"),
        "{error}"
    );
    let many: Vec<Bus> = (0..65)
        .map(|i| a_bus(&format!("b{i:02}"), None, 0.0))
        .collect();
    let error = check(many);
    assert!(
        error.contains("audio.buses is a list of 65; a world lists at most 64 buses"),
        "{error}"
    );
    // A world without the entry validates, and so does one with empty lists.
    let mut world = example_world();
    world.audio = Some(Audio::default());
    world.validate().unwrap();
}

#[test]
fn tracks_and_ducks_are_checked_naming_the_field() {
    let check = |audio: Audio| {
        let mut world = example_world();
        world.audio = Some(audio);
        world.validate().unwrap_err().to_string()
    };
    let with_track = |t: Track| Audio {
        music: vec![t],
        ..Audio::default()
    };
    let error = check(with_track(a_track("", &["assets/music/a.ogg"])));
    assert!(
        error.contains("audio.music[0].id is ; a track's id is 1 to 64"),
        "{error}"
    );
    let error = check(with_track(Track {
        files: vec!["assets/music/a.ogg".into()],
        ..Track::default()
    }));
    assert!(error.contains("audio.music[0].id is ;"), "{error}");
    let error = check(with_track(a_track("a", &[])));
    assert!(
        error.contains("audio.music[0].files is empty; a track plays at least one file"),
        "{error}"
    );
    let error = check(with_track(a_track(
        "a",
        &[
            "music/a.ogg",
            "assets/../x.wav",
            "assets/a.mp3",
            "assets//a.wav",
        ],
    )));
    assert!(
        error.contains(
            "audio.music[0].files[0] is music/a.ogg; a path under assets/ to a .wav or an .ogg"
        ),
        "{error}"
    );
    let error = check(with_track(a_track(
        "a",
        &["assets/ok.wav", "assets/../x.wav"],
    )));
    assert!(
        error.contains("audio.music[0].files[1] is assets/../x.wav"),
        "{error}"
    );
    let error = check(with_track(a_track("a", &["assets/ok.wav", "assets/a.mp3"])));
    assert!(
        error.contains("audio.music[0].files[1] is assets/a.mp3"),
        "{error}"
    );
    let many: Vec<String> = (0..65).map(|i| format!("assets/m{i}.ogg")).collect();
    let error = check(with_track(Track {
        id: "a".into(),
        files: many.iter().map(|s| s.as_str()).map(str::to_owned).collect(),
        ..Track::default()
    }));
    assert!(
        error.contains("audio.music[0].files is a list of 65; a track plays at most 64 files"),
        "{error}"
    );
    let error = check(with_track(Track {
        volume_db: -81.0,
        ..a_track("a", &["assets/a.ogg"])
    }));
    assert!(
        error
            .contains("audio.music[0].volume_db is -81; it must be a finite number from -80 to 12"),
        "{error}"
    );
    let error = check(with_track(Track {
        bus: Some("nope".into()),
        ..a_track("a", &["assets/a.ogg"])
    }));
    assert!(
        error.contains("audio.music[0].bus is nope; the name of a bus that exists: the buses are master, effects, music, ui, voice"),
        "{error}"
    );
    let error = check(Audio {
        music: vec![
            a_track("a", &["assets/a.ogg"]),
            a_track("a", &["assets/b.ogg"]),
        ],
        ..Audio::default()
    });
    assert!(
        error.contains("audio.music[1].id is a; the track is listed twice"),
        "{error}"
    );
    let many: Vec<Track> = (0..257)
        .map(|i| a_track(&format!("t{i:03}"), &["assets/a.ogg"]))
        .collect();
    let error = check(Audio {
        music: many,
        ..Audio::default()
    });
    assert!(
        error.contains("audio.music is a list of 257; a world names at most 256 tracks"),
        "{error}"
    );

    let duck = |bus: &str, under: &str, amount_db: f64, attack_s: f64, release_s: f64| Duck {
        bus: bus.into(),
        under: under.into(),
        amount_db,
        attack_s,
        release_s,
    };
    let with_duck = |d: Duck| Audio {
        ducks: vec![d],
        ..Audio::default()
    };
    let error = check(with_duck(duck("musik", BUS_VOICE, -6.0, 0.1, 0.5)));
    assert!(
        error.contains("audio.ducks[0].bus is musik; the name of a bus that exists"),
        "{error}"
    );
    let error = check(with_duck(duck(BUS_MUSIC, "nope", -6.0, 0.1, 0.5)));
    assert!(
        error.contains("audio.ducks[0].under is nope; the name of a bus that exists"),
        "{error}"
    );
    let error = check(with_duck(duck(BUS_MUSIC, BUS_MUSIC, -6.0, 0.1, 0.5)));
    assert!(
        error.contains("audio.ducks[0].under is music; a bus does not duck under itself"),
        "{error}"
    );
    let error = check(with_duck(duck(BUS_MUSIC, BUS_VOICE, 6.0, 0.1, 0.5)));
    assert!(
        error.contains(
            "audio.ducks[0].amount_db is 6; a number of decibels from -80 (to silence) to 0 (none)"
        ),
        "{error}"
    );
    let error = check(with_duck(duck(BUS_MUSIC, BUS_VOICE, -6.0, -0.1, 0.5)));
    assert!(
        error.contains(
            "audio.ducks[0].attack_s is -0.1; it must be a finite number from 0 to 60 seconds"
        ),
        "{error}"
    );
    let error = check(with_duck(duck(BUS_MUSIC, BUS_VOICE, -6.0, 0.1, 61.0)));
    assert!(error.contains("audio.ducks[0].release_s is 61;"), "{error}");
    let mut many: Vec<Duck> = (0..64)
        .map(|i| duck(&format!("b{i:02}"), BUS_VOICE, -6.0, 0.1, 0.5))
        .collect();
    many.push(duck("b00", BUS_MUSIC, -6.0, 0.1, 0.5));
    // The buses exist first: sixty-four, the most a world lists.
    let buses: Vec<Bus> = (0..64)
        .map(|i| a_bus(&format!("b{i:02}"), None, 0.0))
        .collect();
    let error = check(Audio {
        buses,
        ducks: many,
        ..Audio::default()
    });
    assert!(
        error.contains("audio.ducks is a list of 65; a world names at most 64 ducks"),
        "{error}"
    );
    let error = check(Audio {
        ducks: vec![
            duck(BUS_MUSIC, BUS_VOICE, -6.0, 0.1, 0.5),
            duck(BUS_MUSIC, BUS_VOICE, -3.0, 0.1, 0.5),
        ],
        ..Audio::default()
    });
    assert!(
        error.contains("audio.ducks[1] is music under voice; the duck is listed twice"),
        "{error}"
    );
}

#[test]
fn ducks_and_tracks_are_found_by_name() {
    let mut world = full_world();
    world.audio = Some(Audio {
        buses: vec![a_bus("alarm", Some(BUS_MUSIC), 0.0)],
        music: vec![a_track("menu", &["assets/music/menu.ogg"])],
        ducks: vec![
            Duck {
                bus: BUS_MUSIC.into(),
                under: BUS_VOICE.into(),
                amount_db: -6.0,
                attack_s: 0.1,
                release_s: 0.5,
            },
            Duck {
                bus: "alarm".into(),
                under: BUS_VOICE.into(),
                amount_db: -3.0,
                attack_s: 0.1,
                release_s: 0.5,
            },
        ],
    });
    world.validate().unwrap();
    let mixer = Audio::of(&world);
    assert_eq!(
        mixer.track("menu").unwrap().files,
        ["assets/music/menu.ogg"]
    );
    assert_eq!(mixer.track("nope"), None);
    assert_eq!(mixer.ducks_on(BUS_MUSIC).count(), 1);
    assert_eq!(mixer.ducks_on("alarm").count(), 1);
    assert_eq!(mixer.ducks_on(BUS_EFFECTS).count(), 0);
    assert_eq!(
        mixer.duck("alarm", BUS_VOICE).map(|d| d.amount_db),
        Some(-3.0)
    );
    assert_eq!(mixer.duck(BUS_VOICE, "alarm"), None);
}

#[test]
fn a_duck_goes_down_over_its_attack_and_back_over_its_release_by_numbers() {
    let duck = Duck {
        bus: "music".into(),
        under: "voice".into(),
        amount_db: -12.0,
        attack_s: 0.2,
        release_s: 1.0,
    };
    // Silent: nothing; from the first moment of speech it goes down, straight in decibels.
    assert_eq!(duck_db(&duck, None, None), 0.0);
    assert_eq!(duck_db(&duck, Some(0.0), None), 0.0);
    assert_eq!(duck_db(&duck, Some(0.1), None), -6.0);
    assert_eq!(duck_db(&duck, Some(0.2), None), -12.0);
    assert_eq!(duck_db(&duck, Some(30.0), None), -12.0);
    // Released from where it was: back over a second.
    assert_eq!(duck_db(&duck, None, Some((-12.0, 0.0))), -12.0);
    assert_eq!(duck_db(&duck, None, Some((-12.0, 0.5))), -6.0);
    assert_eq!(duck_db(&duck, None, Some((-12.0, 1.0))), 0.0);
    assert_eq!(duck_db(&duck, None, Some((-12.0, 9.0))), 0.0);
    // An attack cut short releases from where it got to.
    assert_eq!(duck_db(&duck, None, Some((-6.0, 0.25))), -4.5);
    // No times: at once; a release from silence measured as minus infinity is the amount.
    let at_once = Duck {
        attack_s: 0.0,
        release_s: 0.0,
        ..duck.clone()
    };
    assert_eq!(duck_db(&at_once, Some(0.0), None), -12.0);
    assert_eq!(duck_db(&at_once, None, Some((-12.0, 0.0))), 0.0);
    assert_eq!(duck_db(&duck, None, Some((f64::NEG_INFINITY, 0.0))), -12.0);
    // The amount is kept to what a duck may be.
    let too_much = Duck {
        amount_db: -200.0,
        ..duck
    };
    assert_eq!(duck_db(&too_much, Some(1.0), None), -80.0);
}
