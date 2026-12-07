//! Playing a clip by name (`anim.play`; `docs/design/animation.md`, *Playing a clip by name*),
//! drawn: the simulation plays a clip of the mannequin's file and the character is drawn with
//! it over its locomotion's pose, on the joints of the play's layer and by the play's weight,
//! as an engine session says of it. Standing, a whole-body clip moves the whole body and the
//! same clip as the upper body's layer leaves the legs; walking, a wave on the upper body
//! leaves the legs their walk (`anim-play-wave.png`); a clip the model does not hold moves
//! nothing and is said with the picture's problems. The proof is pictures compared by pixel
//! counts: the mannequin is a human body. No picture is written unless `GAMECRAFT_OUT_DIR`
//! names a folder (then `anim-play/` below it holds the stills). The GPU test skips without an
//! adapter (and fails with `GAMECRAFT_REQUIRE_GPU=1`). The pure maths are `src/plays.rs`'s.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]
mod common;

use common::glb::accessor;
use common::skinned::*;
use gamecraft_engine::Session;
use gamecraft_project::model::split_glb;
use gamecraft_project::textures::pack_glb;
use gamecraft_render::plays::{ClipPlay, PlayLayer};
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer};
use gamecraft_world::{EntityId, ModelClip, ModelClips};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The front, from a little further off: the whole body with room to crouch.
fn whole() -> Camera {
    Camera {
        position: [-2.0, 1.5, -3.6],
        target: [0.0, 0.9, 0.0],
        fov_y_deg: 60.0,
    }
}

/// The front of a body from its right, closer: the still's view.
fn front_right() -> Camera {
    Camera {
        position: [1.7, 1.4, -2.7],
        target: [0.0, 1.0, 0.0],
        fov_y_deg: 60.0,
    }
}

/// A still from `camera` at `time_s`: written under `GAMECRAFT_OUT_DIR/anim-play/` when a
/// folder is named.
fn still(r: &mut WorldRenderer, camera: Camera, time_s: f64, name: &str) -> Picture {
    let size = if name == "anim-play-wave.png" {
        (1280, 720)
    } else {
        (360, 480)
    };
    let p = r
        .render(&PictureRequest {
            width: size.0,
            height: size.1,
            camera,
            time_s,
            shadow_filter: None,
            exposure: None,
        })
        .unwrap();
    if let Some(dir) = std::env::var_os("GAMECRAFT_OUT_DIR") {
        let dir = std::path::PathBuf::from(dir).join("anim-play");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(
            &path,
            gamecraft_render::encode_png(&p.rgba, p.width, p.height).unwrap(),
        )
        .unwrap();
        println!("wrote {}", path.display());
    }
    p
}

/// Pixels of `a` that differ from `b` in the rows from `from` down, by more than two levels
/// in a channel.
fn differing_from_row(a: &Picture, b: &Picture, from: usize) -> usize {
    let w = a.width as usize;
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .enumerate()
        .filter(|(i, (p, q))| {
            i / w >= from && p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 2)
        })
        .count()
}

/// What a host hands the renderer for what plays: the simulation's numbers as the renderer
/// takes them (what `gamecraft_automation::PlayState` carries between the two).
fn plays_of(session: &Session) -> BTreeMap<EntityId, ClipPlay> {
    let Some(sim) = session.live() else {
        return BTreeMap::new();
    };
    sim.clips_playing()
        .map(|(id, run)| {
            (
                id,
                ClipPlay {
                    clip: run.clip,
                    time_s: run.time_s,
                    weight: run.weight,
                    looped: run.looping,
                    layer: PlayLayer::of_name(run.layer.name()).unwrap_or(PlayLayer::UpperBody),
                },
            )
        })
        .collect()
}

/// The mannequin with one more clip, `wave` ([`WAVE_S`]), made for this picture: no capture
/// under a licence the engine may ship has a wave (`decisions.md`). The right arm comes up
/// beside the head and the forearm swings at the elbow; no other joint moves. The mannequin's
/// joints rest at the identity in the world's axes, so each key is a turn about the forward
/// axis.
fn wave_body() -> Vec<u8> {
    const DEG: f32 = std::f32::consts::PI / 180.0;
    // (seconds, the upper arm's turn, the forearm's turn), degrees.
    let keys: [(f32, f32, f32); 8] = [
        (0.0, 105.0, 25.0),
        (0.2, 112.0, 55.0),
        (0.4, 112.0, 25.0),
        (0.6, 112.0, 55.0),
        (0.8, 112.0, 25.0),
        (1.0, 112.0, 55.0),
        (1.2, 110.0, 25.0),
        (WAVE_S as f32, 105.0, 25.0),
    ];
    let bytes = body();
    let (text, bin) = split_glb(&bytes).unwrap();
    let mut bin = bin.unwrap().to_vec();
    let mut doc: Value = serde_json::from_slice(text).unwrap();
    let node = |name: &str| {
        doc["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .position(|n| n["name"] == name)
            .unwrap_or_else(|| panic!("the mannequin has a joint `{name}`"))
    };
    let (upper, lower) = (node("upperarm_r"), node("lowerarm_r"));
    let times = accessor(
        &mut doc,
        &mut bin,
        "SCALAR",
        keys.len(),
        &keys.iter().map(|k| k.0).collect::<Vec<_>>(),
    );
    doc["accessors"][times]["min"] = json!(0.0);
    doc["accessors"][times]["max"] = json!(WAVE_S);
    let turns = |pick: fn(&(f32, f32, f32)) -> f32| -> Vec<f32> {
        keys.iter()
            .map(|k| glam::Quat::from_rotation_z(pick(k) * DEG))
            .flat_map(|q| q.to_array())
            .collect()
    };
    let upper_rot = accessor(&mut doc, &mut bin, "VEC4", keys.len(), &turns(|k| k.1));
    let lower_rot = accessor(&mut doc, &mut bin, "VEC4", keys.len(), &turns(|k| k.2));
    doc["animations"].as_array_mut().unwrap().push(json!({
        "name": "wave",
        "samplers": [
            {"input": times, "output": upper_rot},
            {"input": times, "output": lower_rot}
        ],
        "channels": [
            {"sampler": 0, "target": {"node": upper, "path": "rotation"}},
            {"sampler": 1, "target": {"node": lower, "path": "rotation"}}
        ]
    }));
    doc["buffers"] = json!([{"byteLength": bin.len()}]);
    pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// How long the wave is.
const WAVE_S: f64 = 1.6;

#[test]
fn a_played_clip_is_drawn_over_the_pose_on_its_layer_by_its_weight() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    r.provide_asset(BODY, wave_body());
    let (mut world, hf) = flat();
    let id = add(&mut world, "Body", BODY, true, [0.0; 3]);
    assert_eq!(r.sync(&world, Some(&hf)), body_problems());
    let idle = still(&mut r, whole(), 0.0, "idle.png");
    let (bare, _) = flat();
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    let empty = still(&mut r, whole(), 0.0, "empty.png");
    assert_eq!(r.sync(&world, Some(&hf)), body_problems());

    // The simulation plays a clip of the file by name: the whole body, at once (no fade).
    let mut session = Session::new(world.clone());
    session.run("sim.start", &json!({})).unwrap();
    let play = |session: &mut Session, clip: &str, layer: &str| {
        session
            .run(
                "anim.play",
                &json!({"entity": id.0, "clip": clip, "layer": layer, "blend_in_s": 0.0,
                        "blend_out_s": 0.0}),
            )
            .unwrap_or_else(|e| panic!("anim.play {clip}: {e}"))
    };
    play(&mut session, "pose_crouch", "body");
    r.set_plays(plays_of(&session));
    let crouched = still(&mut r, whole(), 0.0, "crouch.png");
    assert!(crouched.problems.is_empty(), "{:?}", crouched.problems);
    let moved = differing(&crouched, &idle);
    let standing = Mask::of(&idle, &empty, idle.height as usize)
        .expect("the body is in the picture")
        .pixels;
    println!("body: {standing} covered, the crouch moves {moved}");
    assert!(
        moved > standing / 4,
        "{standing} covered, the whole body plays the crouch: {moved} differ"
    );

    // The run as the upper body's layer: the arms and the torso go with it, the legs stay.
    play(&mut session, "run", "upper_body");
    session.run("sim.step", &json!({"ticks": 9})).unwrap();
    r.set_plays(plays_of(&session));
    let upper = still(&mut r, whole(), 0.0, "run-upper-body.png");
    assert!(upper.problems.is_empty(), "{:?}", upper.problems);

    // It walks ahead at 1.2 m/s, in place: a picture advances the clips by at most 0.25 s, so
    // two bring the walk past its crossfade.
    r.set_plays(BTreeMap::new());
    r.set_bodies(BTreeMap::from([(
        id,
        BodyMotion {
            velocity: [0.0, 0.0, -1.2],
            ..BodyMotion::default()
        },
    )]));
    let _ = still(&mut r, whole(), 0.25, "walk-0.png");
    let walking = still(&mut r, whole(), 0.5, "walk.png");
    assert!(walking.problems.is_empty(), "{:?}", walking.problems);
    // Every row counts: overcast, nothing but the body differs from an empty world.
    let mask =
        Mask::of(&walking, &empty, walking.height as usize).expect("the body is in the picture");
    let covered = mask.pixels;
    assert!(covered > 3000, "the body is in the picture: {covered}");
    let height = mask.height();
    let (waist, knees) = (mask.y0 + height / 2, mask.y0 + height * 65 / 100);
    let torso =
        differing_from_row(&upper, &idle, mask.y0) - differing_from_row(&upper, &idle, waist);
    let legs = differing_from_row(&upper, &idle, knees);
    println!(
        "upper body: the torso differs in {torso} pixels, the legs in {legs} (rows {}..{}, \
         waist {waist}, knees {knees})",
        mask.y0, mask.y1
    );
    assert!(
        torso > covered / 16,
        "the run's arms move: {torso} of {covered}"
    );
    // The ground's soft shadow under the body goes with the torso: a few per cent of the
    // body's pixels below the knees, where a running pair of legs would move most of them.
    assert!(legs < covered / 10, "the legs keep the idle stance: {legs}");
    assert!(
        legs * 5 < torso,
        "the legs move far less than the torso: {legs} against {torso}"
    );

    // The wave, on the upper body, while the legs walk on. The host handed the clip over as
    // one made to loop, and `loop` was left out: the play loops by its make; the default fade
    // of 0.2 s is over after 12 ticks, where the forearm is at its furthest.
    session.set_model_clips(ModelClips::from([(
        BODY.to_string(),
        vec![ModelClip {
            name: "wave".into(),
            duration_s: WAVE_S,
            loops: true,
        }],
    )]));
    let played = session
        .run("anim.play", &json!({"entity": id.0, "clip": "wave"}))
        .unwrap();
    assert_eq!(played["layer"], json!("upper_body"));
    assert_eq!(played["loop"], json!(true));
    // A looping play has no end, so it reports no length: where it is says `time_s`.
    assert_eq!(played["duration_s"], Value::Null);
    session.run("sim.step", &json!({"ticks": 12})).unwrap();
    let wave = plays_of(&session);
    assert_eq!(wave.len(), 1);
    assert!(
        (wave[&id].time_s - 0.2).abs() < 1e-9,
        "{}",
        wave[&id].time_s
    );
    assert!(
        (wave[&id].weight - 1.0).abs() < 1e-6,
        "{}",
        wave[&id].weight
    );
    r.set_plays(wave);
    // The same time again: the walk is where it was, and only the arm changes.
    let waving = still(&mut r, whole(), 0.5, "wave.png");
    assert!(waving.problems.is_empty(), "{:?}", waving.problems);
    let torso = differing_from_row(&waving, &walking, mask.y0)
        - differing_from_row(&waving, &walking, waist);
    let legs = differing_from_row(&waving, &walking, knees);
    println!("wave over the walk: the arm differs in {torso} pixels, the legs in {legs}");
    assert!(
        torso > covered / 12,
        "the arm comes up: {torso} of {covered}"
    );
    assert!(
        legs * 8 < torso,
        "the legs keep their walk: {legs} against {torso}"
    );
    // The still: the same pose, large.
    let big = still(&mut r, front_right(), 0.5, "anim-play-wave.png");
    assert!(big.problems.is_empty(), "{:?}", big.problems);

    // A clip the model does not hold moves nothing, and is said.
    r.set_plays(
        [(
            id,
            ClipPlay {
                clip: "moonwalk".into(),
                time_s: 0.3,
                weight: 1.0,
                looped: false,
                layer: PlayLayer::Body,
            },
        )]
        .into_iter()
        .collect(),
    );
    let unknown = still(&mut r, whole(), 0.5, "unknown-clip.png");
    assert!(
        differing(&unknown, &walking) <= covered / 100,
        "a clip the model does not hold changes nothing"
    );
    let said: Vec<&String> = unknown
        .problems
        .iter()
        .filter(|p| p.contains("moonwalk"))
        .collect();
    assert_eq!(said.len(), 1, "{:?}", unknown.problems);
    assert!(
        said[0].contains(
            "`Body` plays the clip \"moonwalk\", which its model `characters/mannequin.glb` \\
             does not hold"
        ),
        "{}",
        said[0]
    );
    // The model's clips are named with it, so the nearest can be picked by hand.
    assert!(said[0].contains(", run, walk, wave"), "{}", said[0]);
}
