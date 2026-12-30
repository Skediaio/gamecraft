//! The HUD of the wounds and of a treatment (`docs/design/hud.md`, *Bindings*;
//! `docs/design/ballistics.md`, *Treatment by one key*; 2026-12-30): a profile of the engine's
//! own on the new bindings, drawn over a world where a patient bleeds and a medic treats it.
//! Two stills of 1280x720: the medic's view, which shows what it applies and for whom, and the
//! patient's, which shows its wounds and who treats it. They need a GPU. Without an adapter
//! these tests print one line and pass, unless `GAMECRAFT_REQUIRE_GPU=1`, which turns a
//! missing adapter into a failure.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;
use common::*;
use serde_json::{Value, json};
use std::path::PathBuf;

/// Whether this machine can draw; prints why not, or fails when a GPU is required.
fn has_gpu(error: &str) -> bool {
    if error.contains("no GPU was found") {
        assert!(
            std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() != Ok("1"),
            "GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {error}"
        );
        println!("skipped: no GPU adapter on this machine");
        return false;
    }
    true
}

/// A profile of the engine's own on every new binding: texts and two bars.
fn profile() -> Value {
    json!({
        "gamecraft_hud": 1,
        "id": "wounds",
        "name": "Wounds",
        "widgets": [
            {"kind": "text", "anchor": "top_left", "offset": [0.02, 0.03], "size": 0.024,
             "bind": "wounds.count", "format": "WOUNDS {}", "color": [0.92, 0.9, 0.84, 0.95],
             "backing": [0, 0, 0, 0.45]},
            {"kind": "text", "anchor": "top_left", "offset": [0.02, 0.06], "size": 0.022,
             "bind": "wounds.untreated", "format": "UNTREATED {}",
             "color": [0.92, 0.9, 0.84, 0.95], "backing": [0, 0, 0, 0.45]},
            {"kind": "text", "anchor": "top_left", "offset": [0.02, 0.09], "size": 0.022,
             "bind": "wounds.worst", "format": "WORST {}",
             "color": [0.92, 0.9, 0.84, 0.95], "backing": [0, 0, 0, 0.45]},
            {"kind": "text", "anchor": "top_left", "offset": [0.02, 0.12], "size": 0.022,
             "bind": "wounds.blood_lost_ml", "format": "LOST {1} ML",
             "color": [0.92, 0.9, 0.84, 0.95], "backing": [0, 0, 0, 0.45]},
            {"kind": "text", "anchor": "top_left", "offset": [0.02, 0.15], "size": 0.022,
             "bind": "wounds.worst_ml_per_min", "format": "{0} ML/MIN",
             "color": [0.92, 0.9, 0.84, 0.95], "backing": [0, 0, 0, 0.45]},
            {"kind": "bar", "anchor": "top_left", "offset": [0.02, 0.185], "size": 0.012,
             "bind": "wounds.worst_ml_per_min", "range": [0, 500], "length": 0.18,
             "color": [0.8, 0.25, 0.2, 0.95], "back_color": [0.1, 0.11, 0.09, 0.6]},
            {"kind": "text", "anchor": "top_left", "offset": [0.02, 0.22], "size": 0.022,
             "bind": "applying.kind", "format": "APPLYING A {}",
             "color": [0.62, 0.68, 0.45, 0.95], "backing": [0, 0, 0, 0.45]},
            {"kind": "text", "anchor": "top_left", "offset": [0.02, 0.25], "size": 0.022,
             "bind": "applying.target", "format": "TO {}",
             "color": [0.62, 0.68, 0.45, 0.95], "backing": [0, 0, 0, 0.45]},
            {"kind": "text", "anchor": "top_left", "offset": [0.02, 0.28], "size": 0.022,
             "bind": "applying.zone", "format": "ON THE {}",
             "color": [0.62, 0.68, 0.45, 0.95], "backing": [0, 0, 0, 0.45]},
            {"kind": "text", "anchor": "top_left", "offset": [0.02, 0.31], "size": 0.022,
             "bind": "applying.left_s", "format": "{1} S LEFT",
             "color": [0.62, 0.68, 0.45, 0.95], "backing": [0, 0, 0, 0.45]},
            {"kind": "bar", "anchor": "top_left", "offset": [0.02, 0.345], "size": 0.016,
             "bind": "applying.progress", "range": [0, 1], "length": 0.18,
             "color": [0.62, 0.68, 0.45, 0.95], "back_color": [0.1, 0.11, 0.09, 0.6]},
            {"kind": "text", "anchor": "bottom", "offset": [0, -0.12], "size": 0.026,
             "bind": "treating.by", "format": "{} IS TREATING YOU",
             "color": [0.95, 0.8, 0.4, 0.95], "backing": [0, 0, 0, 0.45]},
            {"kind": "text", "anchor": "bottom", "offset": [0, -0.09], "size": 0.022,
             "bind": "treating.kind", "format": "A {} ON YOUR {treating.zone}",
             "color": [0.95, 0.8, 0.4, 0.95], "backing": [0, 0, 0, 0.45]},
            {"kind": "bar", "anchor": "bottom", "offset": [0, -0.06], "size": 0.018,
             "bind": "treating.progress", "range": [0, 1], "length": 0.24,
             "color": [0.95, 0.8, 0.4, 0.95], "back_color": [0.1, 0.11, 0.09, 0.6]},
            {"kind": "screen_effect", "effect": "vignette", "color": [0.5, 0, 0, 1],
             "bind": "health.bleeding", "curve": [[0, 0], [1, 0.6]]}
        ]
    })
}

/// The project: a pack with the profile, and a world where a patient's right thigh bleeds and
/// a medic with a dressing stands within reach. The world is a project's own (`project.new`'s
/// shape): `world.json` says the name, the seed and the terrain, and a layer file its
/// entities.
fn project(dir: &Temp) {
    let root = dir.path("treat");
    std::fs::create_dir_all(root.join("hud")).unwrap();
    std::fs::create_dir_all(root.join("worlds/wounds/layers")).unwrap();
    let world = json!({
        "gamecraft_world": 1,
        "name": "wounds",
        "seed": 11,
        "default_layer": "range",
        "terrain": {"size_m": 256, "cell_m": 4, "source": {"kind": "flat", "height_m": 0.0}},
        "environment": {"wind_speed_mps": 0.0}
    });
    let layer = json!({
        "gamecraft_layer": 1,
        "entities": [
            {"id": "gun", "name": "Gun", "position": [0.105, 0.0, 0.0], "components": [
                {"type": "launcher", "muzzle_velocity_mps": 922, "mass_kg": 0.00402,
                 "ballistic_coefficient": 135, "dispersion_mrad": 0, "rate_s": 0.1,
                 "magazine": 30, "damage_per_joule": 0.0, "sound_range_m": 0,
                 "diameter_mm": 5.7, "penetrator": 0.6, "tissue_depth_m": 0.2,
                 "muzzle_height_m": 0.4}]},
            {"id": "patient", "name": "Patient", "position": [0.0, 0.0, -10.0], "components": [
                {"type": "character"},
                {"type": "health", "max": 1000, "current": 1000, "armor": 0},
                {"type": "hit_zones", "zones": [
                    {"name": "leg_right", "from": 0.05, "to": 0.47, "radius": 0.4, "offset": 0.35,
                     "damage": 0.6, "limb": "leg_right", "bleed_ml_per_min": 200}]}]},
            {"id": "dressing", "name": "Dressing", "position": [20.0, 0.0, 20.0], "components": [
                {"type": "item"},
                {"type": "treatment", "kind": "dressing",
                 "applies_to": ["limb", "junctional", "truncal"], "duration_s": 8,
                 "stop_share": 0.9}]},
            {"id": "medic", "name": "Medic", "position": [1.5, 0.0, -10.0], "components": [
                {"type": "character"},
                {"type": "health", "max": 1000, "current": 1000, "armor": 0},
                {"type": "container", "slots": [{"name": "kit"}]}]}
        ]
    });
    std::fs::write(
        root.join("worlds/wounds/world.json"),
        serde_json::to_vec_pretty(&world).unwrap(),
    )
    .unwrap();
    std::fs::write(
        root.join("worlds/wounds/layers/range.json"),
        serde_json::to_vec_pretty(&layer).unwrap(),
    )
    .unwrap();
    std::fs::write(
        root.join("pack.json"),
        serde_json::to_vec_pretty(&json!({
            "gamecraft_pack": 1,
            "id": "treat-still",
            "name": "Treatment still",
            "version": "0.1.0",
            "worlds": ["wounds"],
            "license": "MIT",
            "hud": {"profiles": ["hud/wounds.json"], "default": "wounds"}
        }))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(
        root.join("hud/wounds.json"),
        serde_json::to_vec_pretty(&profile()).unwrap(),
    )
    .unwrap();
}

/// The project open and playing, the wound bleeding, and the treatment started.
fn open(dir: &Temp) -> Server {
    let root = dir.0.display().to_string();
    project(dir);
    let mut s = Server::start(
        "serve",
        &[
            "--automation-read-root",
            &root,
            "--automation-write-root",
            &root,
        ],
        &dir.0,
    );
    s.ok("project.open", json!({"path": "treat"}));
    // The dressing goes into the medic's kit before the world plays (a layer file's ids are
    // the project's, so the kit is filled by command).
    s.ok(
        "inventory.move",
        json!({"item": "Dressing", "to": {"container": "Medic", "slot": "kit"}}),
    );
    s.ok("sim.start", json!({}));
    s.ok("sim.fire", json!({"entity": "Gun"}));
    s.ok("sim.step", json!({"ticks": 60}));
    s.ok("hud.set", json!({"profile": "wounds"}));
    s.ok("body.treat", json!({"by": "Medic", "target": "Patient"}));
    // Halfway: 4 s of an application of 8.
    s.ok("sim.step", json!({"ticks": 240}));
    s
}

/// What `hud.state` shows for `for` under the profile: every widget's text.
fn texts(s: &mut Server, for_: &str) -> Vec<String> {
    let state = s.ok("hud.state", json!({"for": for_, "profile": "wounds"}));
    state["widgets"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|w| w["drawn"] == json!(true) && w["kind"] == "text")
        .map(|w| w["text"].as_str().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn the_hud_shows_the_wounds_and_the_treatment_in_a_still() {
    let dir = Temp::new("wounds-stills");
    let mut s = open(&dir);
    // What the state says, before the picture: the medic's own view and the patient's.
    let medic = texts(&mut s, "Medic");
    assert!(
        medic.iter().any(|t| t.contains("APPLYING A dressing")),
        "{medic:?}"
    );
    assert!(medic.iter().any(|t| t.contains("TO Patient")), "{medic:?}");
    assert!(
        medic.iter().any(|t| t.contains("ON THE leg_right")),
        "{medic:?}"
    );
    assert!(medic.iter().any(|t| t.contains("S LEFT")), "{medic:?}");
    assert!(
        !medic.iter().any(|t| t.contains("IS TREATING YOU")),
        "{medic:?}"
    );
    let patient = texts(&mut s, "Patient");
    assert!(
        patient.iter().any(|t| t.contains("WOUNDS 1")),
        "{patient:?}"
    );
    assert!(
        patient.iter().any(|t| t.contains("WORST leg_right")),
        "{patient:?}"
    );
    assert!(
        patient.iter().any(|t| t.contains("Medic IS TREATING YOU")),
        "{patient:?}"
    );
    assert!(
        patient
            .iter()
            .any(|t| t.contains("A dressing ON YOUR leg_right")),
        "{patient:?}"
    );
    // The HUD is the followed character's.
    let still = |file: &str, for_: &str| {
        json!({"width": 1280, "height": 720, "path": file, "hud": "wounds",
               "follow": {"entity": for_}})
    };
    let first = s.reply("view.render", still("medic.png", "Medic"));
    if first["ok"] != true && !has_gpu(first["error"].as_str().unwrap_or("")) {
        return;
    }
    assert_eq!(first["ok"], true, "{first}");
    assert_eq!(first["result"]["problems"], json!([]), "{first}");
    let second = s.reply("view.render", still("patient.png", "Patient"));
    assert_eq!(second["ok"], true, "{second}");
    assert_eq!(second["result"]["problems"], json!([]), "{second}");
    // Done: the wound is dressed, the patient's line is gone.
    s.ok("sim.step", json!({"ticks": 300}));
    let patient = texts(&mut s, "Patient");
    assert!(
        patient.iter().any(|t| t.contains("WORST leg_right"))
            && !patient.iter().any(|t| t.contains("IS TREATING YOU")),
        "{patient:?}"
    );
    let third = s.reply("view.render", still("dressed.png", "Patient"));
    assert_eq!(third["ok"], true, "{third}");
    assert!(s.finish());
    // The stills, for a person to look at: in `GAMECRAFT_OUT_DIR`, else the work's evidence
    // folder next to the checkout (outside git).
    let out = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../out/wounds-evidence"),
        PathBuf::from,
    );
    if std::fs::create_dir_all(&out).is_ok() {
        for name in ["medic", "patient", "dressed"] {
            let _ = std::fs::copy(
                dir.path(&format!("{name}.png")),
                out.join(format!("{name}.png")),
            );
        }
    }
}
