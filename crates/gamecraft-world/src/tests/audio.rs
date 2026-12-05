//! Audio zones and the world's `audio_environment`: the file format, the defaults, what a
//! zone holds and the errors.

use super::{EXAMPLE_PRETTY, example_world, full_world};
use crate::{
    AudioEnvironment, AudioZone, AudioZoneShape, Component, EntityDraft, Launcher, World,
    environment_at,
};

#[test]
fn a_world_saying_nothing_about_zones_keeps_its_text() {
    let world = example_world();
    assert_eq!(world.audio_environment, None);
    let text = world.to_json().unwrap();
    assert_eq!(text, EXAMPLE_PRETTY, "the text is the one it always was");
    assert!(!text.contains("audio"), "nothing is written without it");
    assert_eq!(World::from_json(&text).unwrap(), world);
}

#[test]
fn the_stated_defaults() {
    let a = AudioEnvironment::default();
    assert_eq!(a.environment, "open");
    assert_eq!((a.hdr_window_db, a.hdr_release_s), (40.0, 1.0));
    let a: AudioEnvironment = serde_json::from_str("{}").unwrap();
    assert_eq!(
        a,
        AudioEnvironment::default(),
        "every field left out is the default"
    );
    let z = AudioZone::default();
    assert_eq!(z.shape, AudioZoneShape::Box);
    assert_eq!((z.size, z.height_m, z.depth_m), ([4.0, 4.0], 3.0, 0.0));
    assert_eq!(z.environment, "open");
    assert_eq!(z.priority, 0);
    assert!(z.polygon.is_empty());
    assert_eq!(Launcher::default().sound_event, None);
}

#[test]
fn the_environment_is_written_after_sound_and_only_where_it_is_set() {
    let mut world = full_world();
    world.audio_environment = Some(AudioEnvironment::default());
    let text = world.to_json().unwrap();
    assert!(
        text.contains("\"audio_environment\": {\n    \"environment\": \"open\"\n  }"),
        "{text}"
    );
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, world);
    // After everything else, as the last field.
    assert!(
        text.trim_end()
            .ends_with("\"audio_environment\": {\n    \"environment\": \"open\"\n  }\n}"),
        "{text}"
    );

    world.audio_environment = Some(AudioEnvironment {
        environment: "street".to_owned(),
        hdr_window_db: 30.0,
        hdr_release_s: 0.5,
    });
    let text = world.to_json().unwrap();
    assert!(
        text.contains(
            "\"audio_environment\": {\n    \"environment\": \"street\",\n    \"hdr_window_db\": 30.0,\n    \"hdr_release_s\": 0.5\n  }"
        ),
        "{text}"
    );
    let back = World::from_json(&text).unwrap();
    assert_eq!(back.audio_environment, world.audio_environment);
}

#[test]
fn a_zone_holds_what_lies_between_its_floor_and_ceiling_in_its_footprint() {
    let at = [10.0, 2.0, -4.0];
    let box4 = AudioZone::default();
    assert!(
        box4.contains(at, 0.0, [1.0; 3], [12.0, 3.5, -2.0]),
        "a corner of the box"
    );
    assert!(
        !box4.contains(at, 0.0, [1.0; 3], [12.01, 3.5, -2.0]),
        "just outside"
    );
    assert!(
        !box4.contains(at, 0.0, [1.0; 3], [10.0, 5.01, -4.0]),
        "above the ceiling"
    );
    assert!(
        !box4.contains(at, 0.0, [1.0; 3], [10.0, 1.99, -4.0]),
        "below the floor"
    );
    let cellar = AudioZone {
        depth_m: 1.5,
        ..AudioZone::default()
    };
    assert!(cellar.contains(at, 0.0, [1.0; 3], [10.0, 0.5, -4.0]));
    assert!(!cellar.contains(at, 0.0, [1.0; 3], [10.0, 0.49, -4.0]));
    // Turned 90 degrees, a box of 4 by 2 is 2 by 4 in the world.
    let slab = AudioZone {
        size: [4.0, 2.0],
        ..AudioZone::default()
    };
    assert!(slab.contains(at, 0.0, [1.0; 3], [11.9, 2.0, -4.0]));
    assert!(!slab.contains(at, 0.0, [1.0; 3], [10.0, 2.0, -1.9]));
    assert!(
        slab.contains(at, 90.0, [1.0; 3], [10.0, 2.0, -2.1]),
        "2 m along z once turned"
    );
    assert!(
        !slab.contains(at, 90.0, [1.0; 3], [10.0, 2.0, -1.9]),
        "past its 2 m"
    );
    assert!(
        !slab.contains(at, 90.0, [1.0; 3], [11.9, 2.0, -4.0]),
        "1 m along x once turned"
    );
    // Scaled twice: the box is 8 by 8 and 6 high.
    assert!(box4.contains(at, 0.0, [2.0; 3], [13.9, 2.0, -4.0]));
    assert!(box4.contains(at, 0.0, [2.0; 3], [10.0, 7.9, -4.0]));
    assert!(!box4.contains(at, 0.0, [2.0; 3], [14.1, 2.0, -4.0]));
    // A polygon: the triangle under x + z = 6 in the entity's frame.
    let triangle = AudioZone {
        shape: AudioZoneShape::Polygon,
        polygon: vec![[0.0, 0.0], [6.0, 0.0], [0.0, 6.0]],
        height_m: 2.5,
        ..AudioZone::default()
    };
    assert!(triangle.contains(at, 0.0, [1.0; 3], [11.0, 2.0, -3.0]));
    assert!(
        triangle.contains(at, 0.0, [1.0; 3], [13.0, 4.4, -2.0]),
        "a corner, 5 + 1"
    );
    assert!(
        !triangle.contains(at, 0.0, [1.0; 3], [15.0, 2.0, -2.0]),
        "x + z = 7"
    );
    assert!(
        !triangle.contains(at, 0.0, [1.0; 3], [10.0, 1.0, -3.0]),
        "under the floor"
    );
    // Turned 90 degrees, the triangle lies to the other side: its x runs along -z.
    assert!(
        !triangle.contains(at, 90.0, [1.0; 3], [11.0, 2.0, -3.0]),
        "local (-1, 1)"
    );
    assert!(
        triangle.contains(at, 90.0, [1.0; 3], [10.5, 2.0, -5.0]),
        "local (1, 0.5)"
    );
    assert!(
        triangle.contains(at, 90.0, [1.0; 3], [11.0, 2.0, -4.5]),
        "local (0.5, 1)"
    );
    assert!(
        !triangle.contains(at, 90.0, [1.0; 3], [10.5, 2.0, -3.0]),
        "local (-1, 0.5)"
    );
    // Nothing that is not a number is inside.
    assert!(!box4.contains(at, 0.0, [1.0; 3], [f64::NAN, 2.0, -4.0]));
    assert!(!box4.contains([f64::NAN, 0.0, 0.0], 0.0, [1.0; 3], [10.0, 2.0, -4.0]));
}

#[test]
fn a_zone_round_trips_and_a_launcher_its_event() {
    let mut world = full_world();
    let id = world
        .add_entity(EntityDraft {
            name: "Street".into(),
            position: [0.0, 0.0, 0.0],
            rotation_y_deg: 30.0,
            components: vec![Component::AudioZone(AudioZone {
                shape: AudioZoneShape::Polygon,
                polygon: vec![[-6.0, -8.0], [6.0, -8.0], [6.0, 8.0], [-6.0, 8.0]],
                depth_m: 0.2,
                environment: "street".into(),
                priority: 3,
                ..AudioZone::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let text = world.to_json().unwrap();
    assert!(text.contains("\"type\": \"audio_zone\""), "{text}");
    assert!(text.contains("\"environment\": \"street\""), "{text}");
    assert!(text.contains("\"priority\": 3"), "{text}");
    assert!(text.contains("\"shape\": \"polygon\""), "{text}");
    assert!(text.contains("\"depth_m\": 0.2"), "{text}");
    assert!(text.contains("6.0,"), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, world);
    let zone = back.entity(id).unwrap().audio_zone().unwrap();
    assert_eq!(zone.environment, "street");
    assert_eq!(zone.priority, 3);
    assert!(world.entity(id).unwrap().zone().is_none(), "not a `zone`");

    let mut launcher = Launcher::default();
    assert!(
        !serde_json::to_string(&launcher)
            .unwrap()
            .contains("sound_event")
    );
    launcher.sound_event = Some("rifle.shot".into());
    assert!(
        serde_json::to_string(&launcher)
            .unwrap()
            .contains("\"sound_event\":\"rifle.shot\"")
    );
    let l: Launcher = serde_json::from_str(r#"{"sound_event": "crack.5.56"}"#).unwrap();
    assert_eq!(l.sound_event.as_deref(), Some("crack.5.56"));
}

#[test]
fn the_environment_at_a_point_is_that_of_the_zone_of_the_highest_priority() {
    let mut world = World::new("zones", 5);
    let zone = |environment: &str, priority: i32, height_m: f64| {
        Component::AudioZone(AudioZone {
            size: [8.0, 8.0],
            height_m,
            environment: environment.into(),
            priority,
            ..AudioZone::default()
        })
    };
    // A street around the origin, 6 m high; a room of higher priority within it, 3 m high,
    // added later (a higher id); and a cellar of the street's priority under the ground.
    world
        .add_entity(EntityDraft {
            name: "Street".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![zone("street", 1, 6.0)],
            ..EntityDraft::default()
        })
        .unwrap();
    world
        .add_entity(EntityDraft {
            name: "Room".into(),
            position: [1.0, 0.0, 0.0],
            components: vec![zone("interior_small", 2, 3.0)],
            ..EntityDraft::default()
        })
        .unwrap();
    world
        .add_entity(EntityDraft {
            name: "Cellar".into(),
            position: [20.0, -3.0, 0.0],
            components: vec![zone("cellar", 1, 2.0)],
            ..EntityDraft::default()
        })
        .unwrap();
    // Outside every zone: the world's default, then its own word.
    assert_eq!(environment_at(&world, [100.0, 1.0, 100.0]), "open");
    world.audio_environment = Some(AudioEnvironment {
        environment: "field".into(),
        ..AudioEnvironment::default()
    });
    assert_eq!(environment_at(&world, [100.0, 1.0, 100.0]), "field");
    assert_eq!(environment_at(&world, [-3.5, 1.0, 0.0]), "street");
    assert_eq!(
        environment_at(&world, [-3.0, 1.0, 0.0]),
        "interior_small",
        "the room's edge is in"
    );
    assert_eq!(
        environment_at(&world, [1.0, 1.0, 0.0]),
        "interior_small",
        "the higher priority"
    );
    assert_eq!(
        environment_at(&world, [1.0, 2.95, 0.0]),
        "interior_small",
        "under the ceiling"
    );
    assert_eq!(
        environment_at(&world, [1.0, 3.05, 0.0]),
        "street",
        "above it"
    );
    assert_eq!(
        environment_at(&world, [20.0, -2.0, 0.0]),
        "cellar",
        "below the ground"
    );
    assert_eq!(
        environment_at(&world, [20.0, 0.5, 0.0]),
        "field",
        "above the cellar's ceiling"
    );
    assert_eq!(
        environment_at(&world, [f64::NAN, 0.0, 0.0]),
        "field",
        "a point that is not one is in no zone"
    );
}

#[test]
fn what_is_wrong_is_refused_naming_the_field() {
    let zone = |zone: AudioZone| {
        let mut world = full_world();
        world.add_entity(EntityDraft {
            components: vec![Component::AudioZone(zone)],
            ..EntityDraft::default()
        })
    };
    for (bad, needle) in [
        (
            AudioZone {
                environment: String::new(),
                ..AudioZone::default()
            },
            "audio_zone.environment",
        ),
        (
            AudioZone {
                environment: "a street".into(),
                ..AudioZone::default()
            },
            "audio_zone.environment",
        ),
        (
            AudioZone {
                environment: ".street".into(),
                ..AudioZone::default()
            },
            "audio_zone.environment",
        ),
        (
            AudioZone {
                size: [-1.0, 4.0],
                ..AudioZone::default()
            },
            "audio_zone.size[0]",
        ),
        (
            AudioZone {
                height_m: 0.0,
                ..AudioZone::default()
            },
            "audio_zone.height_m",
        ),
        (
            AudioZone {
                depth_m: -1.0,
                ..AudioZone::default()
            },
            "audio_zone.depth_m",
        ),
        (
            AudioZone {
                shape: AudioZoneShape::Polygon,
                polygon: vec![[0.0, 0.0], [1.0, 1.0]],
                ..AudioZone::default()
            },
            "audio_zone.polygon",
        ),
        (
            AudioZone {
                shape: AudioZoneShape::Polygon,
                polygon: vec![[0.0, 0.0], [1.0, 20_001.0], [1.0, 1.0]],
                ..AudioZone::default()
            },
            "audio_zone.polygon[1][1]",
        ),
    ] {
        let e = zone(bad).unwrap_err().to_string();
        assert!(e.contains(needle), "{needle}: {e}");
    }
    assert!(zone(AudioZone::default()).is_ok());
    let poly = AudioZone {
        shape: AudioZoneShape::Polygon,
        polygon: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
        ..AudioZone::default()
    };
    assert!(zone(poly).is_ok());

    let environment = |audio: AudioEnvironment| {
        let mut world = full_world();
        world.audio_environment = Some(audio);
        world.to_json()
    };
    for (audio, needle) in [
        (
            AudioEnvironment {
                environment: "".into(),
                ..AudioEnvironment::default()
            },
            "audio_environment.environment",
        ),
        (
            AudioEnvironment {
                hdr_window_db: -1.0,
                ..AudioEnvironment::default()
            },
            "audio_environment.hdr_window_db",
        ),
        (
            AudioEnvironment {
                hdr_release_s: 0.0,
                ..AudioEnvironment::default()
            },
            "audio_environment.hdr_release_s",
        ),
    ] {
        let e = environment(audio).unwrap_err().to_string();
        assert!(e.contains(needle), "{needle}: {e}");
    }
    assert!(environment(AudioEnvironment::default()).is_ok());

    let launcher = |sound_event: &str| {
        let mut world = full_world();
        world.add_entity(EntityDraft {
            components: vec![Component::Launcher(Launcher {
                sound_event: Some(sound_event.to_owned()),
                ..Launcher::default()
            })],
            ..EntityDraft::default()
        })
    };
    for (name, needle) in [
        ("", "launcher.sound_event"),
        ("has space", "launcher.sound_event"),
        (".hidden", "launcher.sound_event"),
        ("a..b", "launcher.sound_event"),
    ] {
        let e = launcher(name).unwrap_err().to_string();
        assert!(e.contains(needle), "{needle}: {e}");
    }
    assert!(launcher("rifle.shot").is_ok());
    assert!(launcher("crack_5.56-x").is_ok());
}
