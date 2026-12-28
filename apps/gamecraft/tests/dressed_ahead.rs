//! A dressed body is read ahead, not on the frame (`docs/design/streaming.md`, *Reading off
//! the frame*): what a character's body and gear are drawn without is a function of their
//! files, read by the window's reader after the gear's own jobs, and a build only uploads it.
//! A world of ten dressed characters opens without one frame reading a model for a variant,
//! and the longest frame of the open is said (before the card each variant was read on the
//! frame: a tenth of a second and more a step).
//!
//! The bodies are the repository's base body, split by regions; the vest and the coat are the
//! renderer's tests' own (`crates/gamecraft-render/tests/common`), built from the same
//! skeleton. The project is made in a folder of the test's own. The slowest frames are named
//! by stage: an upload of the preparation (`scene`), or the build of the scene (`build`).
//!
//! Skips without an adapter (and fails with `GAMECRAFT_REQUIRE_GPU=1`).

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft::game::{Game, Start};
use gamecraft::loading::LoadStep;
use gamecraft::view::GameView;
use gamecraft_automation::{Access, Host};
use gamecraft_render::{Quality, headless_gpu};
use gamecraft_world::World;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;

#[allow(dead_code)]
#[path = "../../../crates/gamecraft-render/tests/common/glb.rs"]
mod glb;
#[allow(dead_code)]
#[path = "../../../crates/gamecraft-render/tests/common/skinned.rs"]
mod skinned;

/// The base body (`examples/characters/base-body.glb`): the character split by regions, with
/// more geometry than the mannequin.
const BODY: &str = "characters/base-body.glb";
const VEST: &str = "gear/vest.glb";
const COAT: &str = "gear/coat.glb";
/// How many dressed characters the world shows.
const SOLDIERS: usize = 10;
/// How many times the world is opened: the longest frame of each is said.
const RUNS: usize = 3;

/// One outfit of the real game, as its pack has it (`GAMECRAFT_DRESSED_GEAR`): the meshes
/// its files are copied by, and what the worn list says of them.
struct Big {
    body: &'static str,
    wears: Vec<Value>,
}

/// The files an outfit's models are.
fn big_files(outfits: &[Big]) -> Vec<String> {
    let mut files: Vec<String> = Vec::new();
    for outfit in outfits {
        files.push(outfit.body.to_string());
        for worn in &outfit.wears {
            files.push(worn["mesh"].as_str().unwrap().to_string());
        }
    }
    files.sort();
    files.dedup();
    files
}

/// Two outfits of the real game's gear pack, as its prefabs wear them: an insurgent's (a
/// plaid shirt, grey trousers, a shemagh, sandals and a chest rig) and a marine's (a uniform,
/// boots, a helmet on its socket, gloves and a vest).
fn big_outfits() -> Vec<Big> {
    let worn = |mesh: &str, id: &str, slot: &str, layer: u32, hides: &[&str], mount: &str| {
        let mut w = json!({"mesh": mesh, "id": id, "slot": slot, "layer": layer});
        if !hides.is_empty() {
            w["hides"] = json!(hides);
        }
        if mount != "skeleton" {
            w["mount"] = json!(mount);
            w["first_person"] = json!("third_only");
        }
        w
    };
    let limbs = [
        "body_torso",
        "body_upperarm_l",
        "body_upperarm_r",
        "body_forearm_l",
        "body_forearm_r",
    ];
    let legs = [
        "body_pelvis",
        "body_thigh_l",
        "body_thigh_r",
        "body_shin_l",
        "body_shin_r",
    ];
    vec![
        Big {
            body: "characters/insurgent-a.glb",
            wears: vec![
                worn(
                    "gear/insurgent-2004/shirt-plaid_blender.glb",
                    "shirt_plaid",
                    "uniform_top",
                    20,
                    &limbs,
                    "skeleton",
                ),
                worn(
                    "gear/insurgent-2004/trousers-grey_blender.glb",
                    "trousers_grey",
                    "uniform_bottom",
                    10,
                    &legs,
                    "skeleton",
                ),
                worn(
                    "gear/insurgent-2004/shemagh-draped-red_blender.glb",
                    "shemagh",
                    "face",
                    30,
                    &[],
                    "skeleton",
                ),
                worn(
                    "gear/insurgent-2004/sandals-blue.glb",
                    "sandals",
                    "boots",
                    30,
                    &[],
                    "skeleton",
                ),
                worn(
                    "gear/insurgent-2004/rig_blender.glb",
                    "rig",
                    "chest_rig",
                    50,
                    &[],
                    "skeleton",
                ),
            ],
        },
        Big {
            body: "characters/marine-c.glb",
            wears: vec![
                worn(
                    "gear/usmc-2004/uniform-top_blender.glb",
                    "uniform_top",
                    "uniform_top",
                    20,
                    &limbs,
                    "skeleton",
                ),
                worn(
                    "gear/usmc-2004/uniform-bottom_blender.glb",
                    "uniform_bottom",
                    "uniform_bottom",
                    10,
                    &legs,
                    "skeleton",
                ),
                worn(
                    "gear/usmc-2004/boots.glb",
                    "boots",
                    "boots",
                    30,
                    &["body_foot_l", "body_foot_r"],
                    "skeleton",
                ),
                worn(
                    "gear/usmc-2004/helmet_blender.glb",
                    "helmet",
                    "helmet",
                    50,
                    &[],
                    "socket_head",
                ),
                worn(
                    "gear/usmc-2004/gloves-tan.glb",
                    "gloves",
                    "gloves",
                    30,
                    &["body_hand_l", "body_hand_r"],
                    "skeleton",
                ),
                worn(
                    "gear/usmc-2004/vest_blender.glb",
                    "vest",
                    "armour",
                    40,
                    &[],
                    "skeleton",
                ),
            ],
        },
    ]
}

/// Where the real game's models are ([`Big`]): `GAMECRAFT_DRESSED_GEAR` names a folder laid
/// out as a pack's `assets/`. The counts are the same without it; the times are the game's
/// only with it.
fn big_source() -> Option<PathBuf> {
    std::env::var_os("GAMECRAFT_DRESSED_GEAR").map(PathBuf::from)
}

static SERIAL: Mutex<()> = Mutex::new(());

fn gpu() -> Option<(MutexGuard<'static, ()>, wgpu::Device, wgpu::Queue)> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some((guard, device.clone(), queue.clone())),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

/// A project whose world shows ten characters in the mannequin, half in a vest and half in a
/// coat under the vest, in a folder of the test's own (removed when dropped).
struct Made(PathBuf);

impl Drop for Made {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(host: &mut Host, command: &str, params: Value) -> Value {
    let line = json!({"id": 1, "method": "engine.execute",
        "params": {"command": command, "params": params}});
    let reply = gamecraft_automation::rpc::handle_line(host, &line.to_string()).expect("an answer");
    let reply: Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(reply["ok"], true, "{command}: {reply}");
    reply["result"].clone()
}

fn made() -> Made {
    let made =
        Made(std::env::temp_dir().join(format!("gamecraft-dressed-ahead-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&made.0);
    std::fs::create_dir_all(&made.0).unwrap();
    let root = Some(std::fs::canonicalize(&made.0).unwrap());
    let access = Access {
        read_root: root.clone(),
        write_root: root,
        ..Access::default()
    };
    let mut host = Host::new(World::new("dressed", 11), access);
    run(
        &mut host,
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    );
    // The outfits: the real game's when its folder is named, else the test's own (a vest over
    // the torso, and under it, on half of them, a coat whose torso the vest covers).
    let big = big_source().map(|_| big_outfits());
    let outfits: Vec<(String, Vec<Value>)> = match &big {
        Some(outfits) => outfits
            .iter()
            .map(|o| (o.body.to_string(), o.wears.clone()))
            .collect(),
        None => {
            let vest = json!({"mesh": VEST, "id": "vest", "slot": "armour", "layer": 40,
                "hides": ["body_torso"]});
            let coat = json!({"mesh": COAT, "id": "coat", "slot": "uniform_top", "layer": 20,
                "hides": ["body_torso"]});
            vec![
                (BODY.to_string(), vec![vest.clone()]),
                (BODY.to_string(), vec![coat, vest]),
            ]
        }
    };
    for i in 0..SOLDIERS {
        let (body, wears) = &outfits[i % outfits.len()];
        run(
            &mut host,
            "entity.add",
            json!({"name": format!("Soldier {i}"), "at": [-9.0 + 2.0 * i as f64, -6.0],
                "components": [{"type": "character"},
                    {"type": "model", "asset": body, "wears": wears}]}),
        );
    }
    run(
        &mut host,
        "project.new",
        json!({"path": "game", "id": "dressed", "name": "Dressed", "world": "main"}),
    );
    // The models, where the pack keeps them.
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let copy = |from: &Path, to: &str| {
        let to = made.0.join("game/assets").join(to);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(from, &to)
            .unwrap_or_else(|e| panic!("{} -> {}: {e}", from.display(), to.display()));
    };
    match (&big, big_source()) {
        (Some(outfits), Some(from)) => {
            for file in big_files(outfits) {
                copy(&from.join(&file), &file);
                let record = format!("{file}.license.json");
                if from.join(&record).exists() {
                    copy(&from.join(&record), &record);
                }
            }
        }
        _ => {
            for file in ["base-body.glb", "base-body.glb.license.json"] {
                copy(
                    &repo.join("examples/characters").join(file),
                    &format!("characters/{file}"),
                );
            }
            let gear = made.0.join("game/assets/gear");
            std::fs::create_dir_all(&gear).unwrap();
            std::fs::write(gear.join("vest.glb"), skinned::vest()).unwrap();
            std::fs::write(gear.join("coat.glb"), skinned::coat()).unwrap();
            let record = r#"{"license": "CC0-1.0", "author": "GameCraft's tests",
                "title": "A garment on the mannequin's skeleton", "source_url": "https://example.org/gear"}"#;
            std::fs::write(gear.join("vest.glb.license.json"), record).unwrap();
            std::fs::write(gear.join("coat.glb.license.json"), record).unwrap();
        }
    }
    run(&mut host, "project.open", json!({"path": "game"}));
    made
}

/// The world plays at once, as a window starts it.
fn playing() -> Start {
    Start {
        menu: false,
        ..Start::default()
    }
}

/// What one open cost: its longest frame, the longest of the preparation's uploads (where a
/// variant was read on the frame before the card), and the frames that took long, by stage.
#[derive(Default)]
struct Open {
    frames: usize,
    longest_ms: f64,
    longest_upload_ms: f64,
    /// The frames over [`SLOW_MS`], as (milliseconds, the stage, done of total uploads).
    slow: Vec<(f64, String, u64, u64)>,
}

/// A frame slower than this is named.
const SLOW_MS: f64 = 20.0;

/// The window's own frames, from the first to the one that shows the world: what the app
/// does in a frame (`App::frame`), each timed whole: the files taken in, the loading's step
/// (its uploads, a thing a step), and on the frame whose step is idle the scene built
/// ([`GameView::advance`]). The open is over when nothing loads after that frame. Nothing is
/// drawn and no pipeline is compiled beside: on a software adapter a picture costs more than
/// everything else here together, and the card is about the frames' work, not the drawing.
fn open(game: &mut Game, view: &mut GameView) -> Open {
    let mut out = Open::default();
    let began = Instant::now();
    loop {
        let before = view.loading_state(game);
        let (stage, done, total) = (
            before["stage"].as_str().unwrap_or("").to_string(),
            before["done"].as_u64().unwrap_or(0),
            before["total"].as_u64().unwrap_or(0),
        );
        let clock = Instant::now();
        if game.has_deferred() {
            game.note_uploaded(view.uploaded_images());
        }
        view.provide_assets(game.poll_assets());
        view.provide_models_ahead(game.take_models_ahead());
        view.provide_variants_ahead(game.take_variants_ahead());
        view.provide_decoded_ahead(game.take_decoded_ahead());
        let step = view.load_step(game, None, game.assets_progress());
        let built = step == LoadStep::Idle;
        if built {
            // The preparation is over: this frame builds the scene.
            view.advance(game).unwrap();
        }
        let ms = clock.elapsed().as_secs_f64() * 1000.0;
        out.frames += 1;
        out.longest_ms = out.longest_ms.max(ms);
        if !built && stage == "scene" && total > 0 {
            out.longest_upload_ms = out.longest_upload_ms.max(ms);
        }
        if ms >= SLOW_MS {
            let stage = if built { "build".to_string() } else { stage };
            out.slow.push((ms, stage, done, total));
        }
        if built && !view.loading() {
            break;
        }
        assert!(
            began.elapsed().as_secs() < 600,
            "loading does not end: {before}"
        );
    }
    out
}

#[test]
fn ten_dressed_characters_open_without_a_frame_reading_a_variant() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let made = made();
    let mut longest = Vec::new();
    for run in 0..RUNS {
        let mut game =
            Game::from_project(&made.0.join("game"), &playing()).expect("the project opens");
        let mut view = GameView::new(
            device.clone(),
            queue.clone(),
            Quality::Low,
            None,
            (320, 180),
        );
        view.share_decode_budget(game.decode_budget());
        let opened = open(&mut game, &mut view);
        let gamecraft_render::DecodeCount {
            taken,
            made: made_here,
        } = view.variant_reads();
        println!(
            "run {}: {} frames, the longest {:.1} ms, the longest upload {:.1} ms; variants \
             read: {} taken ahead, {} on the frame; slow frames: {:?}",
            run + 1,
            opened.frames,
            opened.longest_ms,
            opened.longest_upload_ms,
            taken,
            made_here,
            opened.slow
        );
        assert_eq!(view.rebuild_count(), 1, "the scene was built once");
        assert!(!view.loading(), "the world is shown");
        longest.push(opened.longest_upload_ms);
        // The reads of a model for a variant a frame made itself: none, they were read ahead.
        assert_eq!(
            made_here,
            0,
            "a frame read a model for a variant {made_here} times (run {})",
            run + 1
        );
        assert!(
            taken > 0,
            "the variants came from reads ahead (run {})",
            run + 1
        );
    }
    println!("the longest upload frame of each run: {longest:?}");
}
