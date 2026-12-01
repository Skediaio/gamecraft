//! The sound samples a pack names in its `pack.json` (`docs/design/sound.md`, *The samples a
//! pack gives*): read, checked, written back only when there are any.

// Test code: clippy.toml allows these inside `#[test]` functions only, not in the helpers of
// an integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_project::Manifest;

const WITH_SOUNDS: &str = r#"{"gamecraft_pack": 1, "id": "salvo", "worlds": ["fallujah"],
  "sounds": {
    "blast": [
      {"model": "assets/models/weapons/m4.glb",
       "near": "assets/sounds/m4/near.wav", "middle": "assets/sounds/m4/middle.ogg",
       "far": "assets/sounds/m4/far.ogg"},
      {"near": "assets/sounds/shot_near.wav", "middle": "assets/sounds/shot_mid.wav",
       "far": "assets/sounds/shot_far.wav"}
    ],
    "crack": [
      {"diameter_mm": 5.56, "samples": [
        {"miss_m": 1.0, "file": "assets/sounds/556/crack_1m.wav"},
        {"miss_m": 5.0, "file": "assets/sounds/556/crack_5m.wav"},
        {"miss_m": 20.0, "file": "assets/sounds/556/crack_20m.wav"},
        {"miss_m": 50.0, "file": "assets/sounds/556/crack_50m.wav"}]},
      {"samples": [{"miss_m": 5.0, "file": "assets/sounds/crack.wav"}]}
    ],
    "step": "assets/sounds/step_gravel.wav",
    "impact": "assets/sounds/impact_dirt.wav"
  }}"#;

#[test]
fn a_pack_names_its_sound_samples_and_keeps_them_when_saved() {
    let m = Manifest::parse(WITH_SOUNDS, "pack.json").unwrap();
    assert_eq!(m.sounds.blast.len(), 2);
    assert_eq!(
        m.sounds.blast[0].model.as_deref(),
        Some("assets/models/weapons/m4.glb")
    );
    assert_eq!(m.sounds.blast[0].far, "assets/sounds/m4/far.ogg");
    assert!(
        m.sounds.blast[1].model.is_none(),
        "the default of the other launchers"
    );
    assert_eq!(m.sounds.crack[0].diameter_mm, Some(5.56));
    assert_eq!(m.sounds.crack[0].samples.len(), 4);
    assert!(m.sounds.crack[1].diameter_mm.is_none());
    assert_eq!(
        m.sounds.step.as_deref(),
        Some("assets/sounds/step_gravel.wav")
    );
    assert_eq!(
        m.sounds.paths().len(),
        13,
        "each file once: {:?}",
        m.sounds.paths()
    );
    assert!(m.sounds.paths().windows(2).all(|w| w[0] < w[1]), "in order");
    let text = m.to_text().unwrap();
    assert!(text.contains("\"sounds\""), "{text}");
    assert!(text.contains("\"miss_m\": 5.0"), "{text}");
    // Read back, the same.
    let again = Manifest::parse(&text, "pack.json").unwrap();
    assert_eq!(again, m);
}

#[test]
fn a_pack_without_samples_writes_no_sounds_key() {
    let m = Manifest::parse(r#"{"id": "tiny", "worlds": ["w"]}"#, "pack.json").unwrap();
    assert!(m.sounds.is_empty());
    let text = m.to_text().unwrap();
    assert!(!text.contains("sounds"), "{text}");
}

#[test]
fn samples_outside_the_assets_or_of_another_kind_are_refused_naming_the_field() {
    for (bad, needle) in [
        (r#"{"step": "sounds/step.wav"}"#, "sounds.step"),
        (r#"{"step": "assets/../secret.wav"}"#, "sounds.step"),
        (r#"{"step": "assets/sounds/step.mp3"}"#, "sounds.step"),
        (r#"{"step": "/assets/sounds/step.wav"}"#, "sounds.step"),
        (
            r#"{"blast": [{"near": "assets/a.wav", "middle": "assets/b.mp3", "far": "assets/c.wav"}]}"#,
            "sounds.blast[0].middle",
        ),
        (
            r#"{"blast": [{"model": "models/m4.glb", "near": "assets/a.wav", "middle": "assets/b.wav", "far": "assets/c.wav"}]}"#,
            "sounds.blast[0].model",
        ),
        (r#"{"crack": [{"samples": []}]}"#, "sounds.crack[0].samples"),
        (
            r#"{"crack": [{"diameter_mm": 0, "samples": [{"miss_m": 1, "file": "assets/a.wav"}]}]}"#,
            "sounds.crack[0].diameter_mm",
        ),
        (
            r#"{"crack": [{"samples": [{"miss_m": 0, "file": "assets/a.wav"}]}]}"#,
            "sounds.crack[0].samples[0].miss_m",
        ),
        (
            r#"{"crack": [{"samples": [{"miss_m": 1, "file": "a.wav"}]}]}"#,
            "sounds.crack[0].samples[0].file",
        ),
        (r#"{"noise": "assets/a.wav"}"#, "unknown field"),
    ] {
        let text = format!(r#"{{"id": "tiny", "worlds": ["w"], "sounds": {bad}}}"#);
        let e = Manifest::parse(&text, "pack.json").unwrap_err().to_string();
        assert!(e.contains(needle), "{needle}: {e}");
        assert!(e.contains("pack.json"), "{e}");
    }
}
