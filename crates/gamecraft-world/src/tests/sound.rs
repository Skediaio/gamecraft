//! Sound as data: the world's `sound` settings, a launcher's `sound_db` and a mount's
//! `silences_db`: the file format, the defaults and the errors.

use super::{EXAMPLE_PRETTY, example_world, full_world};
use crate::{Attachment, Component, EntityDraft, Footsteps, Launcher, Model, Sound, World};

#[test]
fn a_world_saying_nothing_about_sound_keeps_its_text() {
    let world = example_world();
    assert_eq!(world.sound, None);
    let text = world.to_json().unwrap();
    assert_eq!(text, EXAMPLE_PRETTY, "the text is the one it always was");
    assert!(!text.contains("sound"), "nothing is written without it");
    // The state hash is a hash of this text (with the characters stilled): the same text,
    // the same hash.
    assert_eq!(World::from_json(&text).unwrap(), world);
}

#[test]
fn the_stated_defaults() {
    let s = Sound::default();
    assert_eq!(
        (s.threshold_db, s.air_db_per_km, s.solid_db, s.impact_db),
        (40.0, 10.0, 6.0, 85.0)
    );
    let f = s.footstep;
    assert_eq!(
        (f.stride_m, f.walk_db, f.run_db, f.crouch_db, f.prone_db),
        (0.75, 60.0, 75.0, 50.0, 45.0)
    );
    assert_eq!(Launcher::default().shot_db(), Launcher::DEFAULT_SHOT_DB);
    assert_eq!(Launcher::DEFAULT_SHOT_DB, 160.0);
    let s: Sound = serde_json::from_str("{}").unwrap();
    assert_eq!(s, Sound::default(), "every field left out is the default");
    let f: Footsteps = serde_json::from_str("{}").unwrap();
    assert_eq!(f, Footsteps::default());
}

#[test]
fn sound_is_written_last_and_only_where_it_is_not_the_default() {
    let mut world = full_world();
    world.sound = Some(Sound::default());
    let text = world.to_json().unwrap();
    assert!(text.contains("\"sound\": {}"), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, world);
    // Where the format writes it: after everything else, as the last field.
    let at = text.find("\"sound\"").unwrap();
    let entities_end = text.rfind("\n  ]").unwrap();
    assert!(at > entities_end, "{text}");
    assert!(text.trim_end().ends_with("\"sound\": {}\n}"), "{text}");

    world.sound = Some(Sound {
        threshold_db: 35.0,
        footstep: Footsteps {
            run_db: 80.0,
            ..Footsteps::default()
        },
        ..Sound::default()
    });
    let text = world.to_json().unwrap();
    assert!(
        text.contains(
            "\"sound\": {\n    \"threshold_db\": 35.0,\n    \"footstep\": {\n      \"run_db\": 80.0\n    }\n  }"
        ),
        "{text}"
    );
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, world);
    assert_eq!(back.sound.as_ref().map(|s| s.threshold_db), Some(35.0));
    assert_eq!(back.sound.as_ref().map(|s| s.footstep.run_db), Some(80.0));
    assert_eq!(back.sound.as_ref().map(|s| s.footstep.walk_db), Some(60.0));
}

#[test]
fn the_example_document_with_sound_reads_back() {
    let text = EXAMPLE_PRETTY.replacen(
        "\n}",
        ",\n  \"sound\": {\"air_db_per_km\": 4.0, \"footstep\": {\"stride_m\": 0.9}}\n}",
        1,
    );
    let world = World::from_json(&text).unwrap();
    let sound = world.sound.as_ref().unwrap();
    assert_eq!(sound.air_db_per_km, 4.0);
    assert_eq!(sound.footstep.stride_m, 0.9);
    assert_eq!(sound.threshold_db, 40.0);
    assert_eq!(sound.footstep.run_db, 75.0);
    world.validate().unwrap();
}

fn invalid(w: &World) -> String {
    w.validate().unwrap_err().to_string()
}

#[test]
fn bad_values_name_the_field() {
    let mut w = full_world();
    for (field, value) in [
        ("threshold_db", -1.0),
        ("air_db_per_km", 1001.0),
        ("solid_db", 1000.0),
        ("impact_db", 201.0),
    ] {
        let text = format!("{{\"{field}\": {value}}}");
        w.sound = Some(serde_json::from_str(&text).unwrap());
        let e = invalid(&w);
        assert!(e.contains(&format!("sound.{field}")), "{field}: {e}");
    }
    for field in ["stride_m", "walk_db", "run_db", "crouch_db", "prone_db"] {
        let text = format!("{{\"footstep\": {{\"{field}\": -5.0}}}}");
        w.sound = Some(serde_json::from_str(&text).unwrap());
        let e = invalid(&w);
        assert!(e.contains(&format!("sound.{field}")), "{field}: {e}");
    }
    w.sound = Some(serde_json::from_str(r#"{"footstep": {"stride_m": 0.0}}"#).unwrap());
    assert!(invalid(&w).contains("sound.stride_m"));
    w.sound = Some(Sound::default());
    w.validate().unwrap();
    let e = serde_json::from_str::<Sound>(r#"{"loudness": 3}"#).unwrap_err();
    assert!(e.to_string().contains("unknown field"), "{e}");
}

#[test]
fn a_launcher_shot_level_is_written_only_when_set() {
    let mut w = full_world();
    let text = w.to_json().unwrap();
    assert!(!text.contains("sound_db"), "no launcher, no level: {text}");
    w.add_entity(EntityDraft {
        name: "Rifle".into(),
        components: vec![Component::Launcher(Launcher {
            sound_db: Some(150.5),
            ..Launcher::default()
        })],
        ..EntityDraft::default()
    })
    .unwrap();
    let text = w.to_json().unwrap();
    assert!(text.contains("\"sound_range_m\": 500.0"), "{text}");
    assert!(text.contains("\"sound_db\": 150.5"), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    let rifle = back.entities().find(|e| e.name == "Rifle").unwrap();
    assert_eq!(rifle.launcher().unwrap().shot_db(), 150.5);
    let other = back.entities().find(|e| e.name == "Crate").unwrap();
    assert_eq!(other.launcher(), None);

    w.entity_mut(rifle.id)
        .unwrap()
        .set_component(Component::Launcher(Launcher {
            sound_db: Some(300.0),
            ..Launcher::default()
        }));
    let e = invalid(&w);
    assert!(e.contains("launcher.sound_db"), "{e}");
}

#[test]
fn a_mount_silences_a_shot_only_when_it_says_so() {
    let mut w = full_world();
    let mut rifle = Model::of("models/launcher.glb");
    rifle
        .attachments
        .push(Attachment::new("muzzle", "models/suppressor.glb"));
    w.add_entity(EntityDraft {
        name: "Rifle".into(),
        components: vec![Component::Model(rifle.clone())],
        ..EntityDraft::default()
    })
    .unwrap();
    let text = w.to_json().unwrap();
    assert!(text.contains("\"socket\": \"muzzle\""), "{text}");
    assert!(!text.contains("silences_db"), "{text}");
    if let Some(Attachment {
        silences_db: silence,
        ..
    }) = rifle.attachments.first_mut()
    {
        *silence = Some(25.0);
    }
    let id = w.entities().find(|e| e.name == "Rifle").unwrap().id;
    w.entity_mut(id)
        .unwrap()
        .set_component(Component::Model(rifle.clone()));
    let text = w.to_json().unwrap();
    assert!(text.contains("\"silences_db\": 25.0"), "{text}");
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, w);
    if let Some(Attachment {
        silences_db: silence,
        ..
    }) = rifle.attachments.first_mut()
    {
        *silence = Some(61.0);
    }
    w.entity_mut(id)
        .unwrap()
        .set_component(Component::Model(rifle));
    let e = invalid(&w);
    assert!(e.contains("model.attachments[0].silences_db"), "{e}");
}
