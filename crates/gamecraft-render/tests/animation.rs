//! Weapon animation without a skeleton: the glTF node animations of a model are read and
//! played on the renderer's clock, started by a launcher's shot; a shot kicks what fired it
//! and lights a muzzle flash. Asserted on pictures (what differs from the model at rest, and
//! what is the same) and on the bookkeeping the renderer keeps. The GPU tests skip without an
//! adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`). The model is built in the test.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_engine::{RecentShot, ShotCycle, ShotKind};
use gamecraft_project::textures::pack_glb;
use gamecraft_render::model;
use gamecraft_render::{
    Camera, Clip, Cycle, Picture, PictureRequest, Play, Playback, Quality, Shot, ShotsDrawn,
    WorldRenderer, headless_gpu,
};
use gamecraft_world::{Character, Component, Emissive, EntityDraft, EntityId, Model, World};
use serde_json::json;
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());

const ASSET: &str = "models/rifle.glb";
/// What is wrong with the rifle's broken `dry` clip, as the file's reader says it.
const DRY: &str = "animation `dry`, channel 0 is not played: animation `dry`, channel 0 has 3 \
                  values where its 2 keys need 6; the other channels play without it";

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

/// A box of `size` with the corner nearest the origin at `at`: 36 positions, two triangles a
/// face.
fn cube(at: [f32; 3], size: f32) -> Vec<[f32; 3]> {
    let corner = |i: u32| {
        [
            at[0] + size * if i & 1 == 0 { 0.0 } else { 1.0 },
            at[1] + size * if i & 2 == 0 { 0.0 } else { 1.0 },
            at[2] + size * if i & 4 == 0 { 0.0 } else { 1.0 },
        ]
    };
    const FACES: [u32; 36] = [
        1, 0, 2, 3, 2, 0, // -x
        4, 5, 6, 7, 6, 5, // +x
        2, 0, 4, 6, 4, 0, // -y
        5, 1, 7, 3, 7, 1, // +y
        6, 7, 2, 3, 2, 7, // +z
        0, 1, 4, 5, 4, 1, // -z
    ];
    FACES.iter().map(|&i| corner(i)).collect()
}

/// A rifle: a body one metre wide and a slide on top of it that the clips move. The animation
/// `fire` slides it back 0.2 m and returns in 0.1 s; `reload` slides it out sideways 0.4 m
/// and back in 0.2 s; `dry` is broken (a key without values), so it is not played and is said.
fn rifle() -> Vec<u8> {
    rifle_built([-0.15, 1.0, -0.15], None)
}

/// [`rifle`] with its slide standing at `slide_at` (the corner of its cube), and the one
/// `material` of its two primitives when given.
fn rifle_built(slide_at: [f32; 3], material: Option<serde_json::Value>) -> Vec<u8> {
    let mut bin: Vec<u8> = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    // `bounds`: the accessor's min and max, which glTF asks of a position accessor.
    let mut push =
        |values: &[f32], kind: &str, count: usize, bounds: Option<([f32; 3], [f32; 3])>| -> usize {
            let offset = bin.len();
            for v in values {
                bin.extend_from_slice(&v.to_le_bytes());
            }
            views
                .push(json!({"buffer": 0, "byteOffset": offset, "byteLength": bin.len() - offset}));
            let mut accessor = json!({
                "bufferView": views.len() - 1,
                "componentType": 5126,
                "count": count,
                "type": kind,
            });
            if let Some((min, max)) = bounds {
                accessor["min"] = json!(min);
                accessor["max"] = json!(max);
            }
            accessors.push(accessor);
            accessors.len() - 1
        };
    let flat = |p: &[[f32; 3]]| p.iter().flatten().copied().collect::<Vec<f32>>();
    let none = None;
    let body = push(
        &flat(&cube([0.0, 0.0, 0.0], 1.0)),
        "VEC3",
        36,
        Some(([0.0; 3], [1.0; 3])),
    );
    let slide = push(
        &flat(&cube(slide_at, 0.3)),
        "VEC3",
        36,
        Some((
            slide_at,
            [slide_at[0] + 0.3, slide_at[1] + 0.3, slide_at[2] + 0.3],
        )),
    );
    let fire_t = push(&[0.0, 0.05, 0.1], "SCALAR", 3, none);
    let fire_v = push(
        &[0.0, 0.0, 0.0, 0.0, 0.0, -0.2, 0.0, 0.0, 0.0],
        "VEC3",
        3,
        none,
    );
    let reload_t = push(&[0.0, 0.1, 0.2], "SCALAR", 3, none);
    let reload_v = push(
        &[0.0, 0.0, 0.0, 0.4, 0.0, 0.0, 0.0, 0.0, 0.0],
        "VEC3",
        3,
        none,
    );
    let dry_t = push(&[0.0, 0.1], "SCALAR", 2, none);
    let dry_v = push(&[0.0, 0.0, 0.0], "VEC3", 1, none);
    let channel =
        |sampler: usize| json!({"sampler": sampler, "target": {"node": 2, "path": "translation"}});
    let mut doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [
            {"name": "rifle", "children": [1, 2]},
            {"name": "body", "mesh": 0},
            {"name": "slide", "mesh": 1},
        ],
        "meshes": [
            {"primitives": [{"attributes": {"POSITION": body}}]},
            {"primitives": [{"attributes": {"POSITION": slide}}]},
        ],
        "animations": [
            {"name": "fire", "samplers": [{"input": fire_t, "output": fire_v, "interpolation": "LINEAR"}], "channels": [channel(0)]},
            {"name": "reload", "samplers": [{"input": reload_t, "output": reload_v, "interpolation": "LINEAR"}], "channels": [channel(0)]},
            {"name": "dry", "samplers": [{"input": dry_t, "output": dry_v, "interpolation": "LINEAR"}], "channels": [channel(0)]},
        ],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": views,
        "accessors": accessors,
    });
    if let Some(material) = material {
        for mesh in doc["meshes"].as_array_mut().expect("the meshes") {
            mesh["primitives"][0]["material"] = json!(0);
        }
        doc["materials"] = json!([material]);
    }
    pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// Two rifles five metres apart: one plays, the other is the control; a still air and a
/// clear sky, so that two pictures at different times differ only by what plays.
fn world() -> (World, EntityId, EntityId) {
    let mut w = World::new("weapons", 1);
    w.environment.wind_speed_mps = 0.0;
    w.environment.cloud_cover = 0.0;
    let mut add = |name: &str, at: [f64; 3]| {
        w.add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components: vec![Component::Model(Model::of(ASSET))],
            ..EntityDraft::default()
        })
        .unwrap()
    };
    let a = add("Rifle A", [0.0, 0.0, 0.0]);
    let b = add("Rifle B", [5.0, 0.0, 0.0]);
    (w, a, b)
}

/// Three characters whose model is the animated rifle ([`rifle`]), five metres apart along
/// x: the first is the player, whose own body a first-person view leaves out of the picture.
fn soldiers() -> (World, [EntityId; 3]) {
    let mut w = World::new("squad", 1);
    w.environment.wind_speed_mps = 0.0;
    w.environment.cloud_cover = 0.0;
    let mut add = |name: &str, at: [f64; 3]| {
        w.add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components: vec![
                Component::Character(Character::default()),
                Component::Model(Model::of(ASSET)),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
    };
    let ids = [
        add("Player", [0.0, 0.0, 0.0]),
        add("Second", [5.0, 0.0, 0.0]),
        add("Third", [10.0, 0.0, 0.0]),
    ];
    (w, ids)
}

/// A close view of what stands at `at`, from its front right.
fn view(at: [f64; 3]) -> Camera {
    Camera {
        position: [at[0] - 1.6, at[1] + 1.3, at[2] - 1.9],
        target: [at[0], at[1] + 0.6, at[2]],
        fov_y_deg: 60.0,
    }
}

fn picture(r: &mut WorldRenderer, camera: Camera, time_s: f64) -> Picture {
    r.render(&PictureRequest {
        width: 160,
        height: 120,
        camera,
        time_s,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

/// Pixels of `a` that differ from `b` by more than two levels in a channel.
fn differing(a: &Picture, b: &Picture) -> usize {
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 2))
        .count()
}

/// The sum of every pixel: what a light or a glow adds to.
fn lit(p: &Picture) -> u64 {
    p.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|px| u64::from(px[0]) + u64::from(px[1]) + u64::from(px[2]))
        .sum()
}

/// Mean (r, g, b) of a square of `half` pixels around (`x`, `y`).
fn mean_around(p: &Picture, x: usize, y: usize, half: usize) -> [f64; 3] {
    let w = p.width as usize;
    let mut sum = [0.0; 3];
    let mut n = 0.0;
    for row in y - half..y + half {
        for col in x - half..x + half {
            let i = (row * w + col) * 4;
            for (k, s) in sum.iter_mut().enumerate() {
                *s += f64::from(p.rgba[i + k]);
            }
            n += 1.0;
        }
    }
    sum.map(|s| s / n)
}

fn luma(c: [f64; 3]) -> f64 {
    (c[0] + c[1] + c[2]) / 3.0
}

fn synced() -> Option<(MutexGuard<'static, ()>, WorldRenderer, EntityId, EntityId)> {
    let (guard, device, queue) = gpu()?;
    let mut r = WorldRenderer::new(device, queue);
    r.provide_asset(ASSET, rifle());
    let (w, a, b) = world();
    assert_eq!(r.sync(&w, None), vec![format!("Model `{ASSET}`: {DRY}")]);
    Some((guard, r, a, b))
}

/// The parts that move glow with the entity's emissive override as the parts at rest do
/// (`feat/model-emissive` and the movers of this file, which met in the integration). A dark
/// rifle whose slide stands 3 m above its body, with the override: at night the slide, a part
/// that moves with the file's animation and is an item of its own, is far brighter than on the
/// same rifle without the override; the body glows as it always did.
#[test]
fn the_moving_parts_glow_with_the_entitys_emissive_override() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut r = WorldRenderer::new(device.clone(), queue.clone());
    let dark = json!({
        "pbrMetallicRoughness": {
            "baseColorFactor": [0.05, 0.05, 0.05, 1.0],
            "metallicFactor": 0.0,
            "roughnessFactor": 1.0,
        }
    });
    r.provide_asset(ASSET, rifle_built([-0.15, 4.0, -0.15], Some(dark)));
    let mut w = World::new("glowing weapons", 1);
    w.environment.time_of_day_h = 0.0;
    w.environment.wind_speed_mps = 0.0;
    w.environment.cloud_cover = 0.0;
    for (name, x, emissive) in [
        ("Plain", 0.0, None),
        (
            "Lit",
            5.0,
            Some(Emissive {
                color: [1.0, 0.5, 0.25],
                strength: 3.0,
            }),
        ),
    ] {
        let mut model = Model::of(ASSET);
        model.emissive = emissive;
        w.add_entity(EntityDraft {
            name: name.into(),
            position: [x, 0.0, 0.0],
            components: vec![Component::Model(model)],
            ..EntityDraft::default()
        })
        .unwrap();
    }
    assert_eq!(r.sync(&w, None), vec![format!("Model `{ASSET}`: {DRY}")]);
    // 3 m in front of each rifle, at the height of the middle of its slide (4.15 m): the
    // slide's face is the middle of the picture, and the body, 3 m lower, is out of it.
    let face = |x: f64, height: f64| Camera {
        position: [x, height, 3.0],
        target: [x, height, 0.0],
        fov_y_deg: 60.0,
    };
    let plain = picture(&mut r, face(0.0, 4.15), 0.0);
    let glowing = picture(&mut r, face(5.0, 4.15), 0.0);
    // Only the broken `dry` clip is said, as at the sync.
    assert_eq!(plain.problems, vec![format!("Model `{ASSET}`: {DRY}")]);
    assert_eq!(glowing.problems, vec![format!("Model `{ASSET}`: {DRY}")]);
    let (dark, lit) = (
        mean_around(&plain, 80, 60, 3),
        mean_around(&glowing, 80, 60, 3),
    );
    println!("SLIDE plain {dark:?} glowing {lit:?}");
    // Without the override on the moving parts the slide would read as the plain rifle's.
    assert!(
        luma(lit) > 2.0 * luma(dark) + 30.0,
        "the slide {lit:?} against the plain rifle's {dark:?}"
    );
    // The body glows too, as it always did: from 3 m in front at its middle height, its front
    // face (2 m away, x 0 to 1 m right of the axis) is the square around (104, 75).
    let body = picture(&mut r, face(5.0, 0.5), 0.0);
    let body = mean_around(&body, 104, 75, 3);
    println!("BODY glowing {body:?}");
    assert!(luma(body) > 2.0 * luma(dark) + 30.0, "the body {body:?}");
}

#[test]
fn a_clip_starts_on_its_event_and_the_model_returns_to_rest() {
    let Some((_guard, mut r, a, b)) = synced() else {
        return;
    };
    let (on_a, on_b) = (view([0.0, 0.0, 0.0]), view([5.0, 0.0, 0.0]));
    let rest_a = picture(&mut r, on_a, 0.0);
    let rest_b = picture(&mut r, on_b, 0.0);
    assert_eq!(r.playback(), &Playback::default());

    // A reload at 10 s: nothing shows before it, the slide is out in the middle of the clip,
    // and only that rifle moves.
    r.shot(a, Shot::Reload, 10.0, [0.0, 1.2, 0.0], None);
    assert_eq!(r.playback().plays().len(), 1);
    assert_eq!(
        differing(&picture(&mut r, on_a, 9.0), &rest_a),
        0,
        "not started"
    );
    assert!(
        differing(&picture(&mut r, on_a, 10.1), &rest_a) > 20,
        "the slide is out"
    );
    assert_eq!(
        differing(&picture(&mut r, on_b, 10.1), &rest_b),
        0,
        "the other rifle"
    );
    // A later shot of the same clip replaces the play.
    r.shot(a, Shot::Reload, 10.4, [0.0, 1.2, 0.0], None);
    assert_eq!(r.playback().plays().len(), 1);
    assert_eq!(r.playback().plays().first().unwrap().start_s, 10.4);
    assert!(
        differing(&picture(&mut r, on_a, 10.5), &rest_a) > 20,
        "played again"
    );
    // The clip over: at rest again, pixel for pixel, and the play is forgotten.
    assert_eq!(
        differing(&picture(&mut r, on_a, 10.7), &rest_a),
        0,
        "at rest"
    );
    assert!(
        r.playback().plays().is_empty(),
        "forgotten: {:?}",
        r.playback()
    );
    // A dry pull: the file's `dry` clip is broken, so nothing moves and the play is forgotten.
    r.shot(b, Shot::Dry, 20.0, [5.0, 1.2, 0.0], None);
    assert_eq!(differing(&picture(&mut r, on_b, 20.0), &rest_b), 0);
    assert!(r.playback().plays().is_empty());
    // A world closed starts with nothing playing.
    r.shot(a, Shot::Fire, 30.0, [0.0, 1.2, 0.0], None);
    r.release_world();
    assert_eq!(r.playback(), &Playback::default());
}

#[test]
fn a_shot_kicks_the_weapon_and_the_camera_and_springs_back() {
    let Some((_guard, mut r, a, b)) = synced() else {
        return;
    };
    let (on_a, on_b) = (view([0.0, 0.0, 0.0]), view([5.0, 0.0, 0.0]));
    let rest_a = picture(&mut r, on_a, 0.0);
    let rest_b = picture(&mut r, on_b, 0.0);

    r.shot(a, Shot::Fire, 10.0, [0.0, 1.2, -0.5], None);
    // The camera of the entity that fired is held up by the kick: near its top 24 ms in,
    // nothing before the shot and from half a second on; another entity's camera does not move.
    assert_eq!(r.recoil_deg(a, 9.0), 0.0);
    let top = r.recoil_deg(a, 10.024);
    assert!(top > 1.8 && top <= 2.0, "{top}");
    assert_eq!(r.recoil_deg(b, 10.024), 0.0);
    assert_eq!(r.recoil_deg(a, 10.5), 0.0);
    // The flash lasts two frames: a picture 10 ms in is lit, one 50 ms in is not.
    let flash = picture(&mut r, on_a, 10.01);
    assert!(
        lit(&flash) > lit(&rest_a) + 2_000,
        "{} {}",
        lit(&flash),
        lit(&rest_a)
    );
    let after_flash = picture(&mut r, on_a, 10.05);
    assert!(
        lit(&after_flash) <= lit(&rest_a) + 2_000,
        "{}",
        lit(&after_flash)
    );
    // The kick outlasts the flash: the weapon is still turned 50 ms in, and everything is at
    // rest again from 10.5 s on.
    assert!(differing(&after_flash, &rest_a) > 10, "still kicked");
    assert_eq!(
        differing(&picture(&mut r, on_a, 10.7), &rest_a),
        0,
        "at rest"
    );
    assert_eq!(
        differing(&picture(&mut r, on_b, 10.024), &rest_b),
        0,
        "the other rifle"
    );
}

/// A host that keeps the last second's shots hands them over together
/// ([`WorldRenderer::set_shots`], what `view.render` does since 2026-12-08, M3 item 13): each
/// starts what the window's [`WorldRenderer::shot`] starts, and the list replaces the one
/// before, so the same shots handed twice are drawn once and a picture handed none after them
/// is at rest. What a picture shows of them is counted.
#[test]
fn a_host_s_shots_replace_the_ones_before_and_start_what_the_window_s_do() {
    let Some((_guard, mut r, a, b)) = synced() else {
        return;
    };
    let on_a = view([0.0, 0.0, 0.0]);
    let rest_a = picture(&mut r, on_a, 0.0);
    let cycle = Cycle {
        rate_s: 0.1,
        reload_s: 2.4,
    };
    // The window's way: the shot, handed once.
    r.shot(a, Shot::Fire, 10.0, [0.0, 1.2, -0.5], Some(cycle));
    let window = r.playback().clone();
    let by_the_window = picture(&mut r, on_a, 10.01);
    // The host's way: the engine's note of the same shot, in a list, handed twice: the same
    // bookkeeping and the same picture, one flash and not two.
    let told = RecentShot {
        entity: a,
        tick: 600,
        kind: ShotKind::Fire,
        at_s: 10.0,
        point: [0.0, 1.2, -0.5],
        cycle: Some(ShotCycle {
            rate_s: 0.1,
            reload_s: 2.4,
        }),
        round: None,
    };
    r.set_shots(&[told.clone()]);
    r.set_shots(&[told.clone()]);
    assert_eq!(r.playback(), &window, "one shot, however often handed");
    assert_eq!(
        r.playback().shots_drawn(10.01),
        ShotsDrawn {
            flashes: 1,
            kicks: 1,
            clips: 1
        }
    );
    assert_eq!(differing(&picture(&mut r, on_a, 10.01), &by_the_window), 0);
    // Two entities' shots: each is its own, and a later shot of an entity replaces its
    // clip and its kick, as the window's shots do.
    r.set_shots(&[
        RecentShot {
            entity: a,
            at_s: 10.05,
            ..told.clone()
        },
        RecentShot {
            entity: b,
            at_s: 10.05,
            ..told.clone()
        },
    ]);
    assert_eq!(
        r.playback().shots_drawn(10.06),
        ShotsDrawn {
            flashes: 2,
            kicks: 2,
            clips: 2
        },
        "{:?}",
        r.playback()
    );
    // The flash is over after two frames and the kick after half a second, and the fitted
    // clip ends with its cycle: a picture half a second on shows nothing of them.
    assert_eq!(r.playback().shots_drawn(10.6), ShotsDrawn::default());
    // Handed none (a second after the shot): nothing plays, and the picture is the one before
    // the shot, pixel for pixel.
    r.set_shots(&[]);
    assert_eq!(r.playback(), &Playback::default());
    assert_eq!(differing(&picture(&mut r, on_a, 10.02), &rest_a), 0);
}

/// A character group's instance list leaves the hidden character's own body out, so an
/// entry's place among the group's ids is not its place in the list (`fix/rows-of`). Three
/// characters of one group, the first hidden: Second's reload is 100 ms in (his slide all the
/// way out) and Third's 50 ms (half way). Each is posed by his own play at his own time (the
/// picture of each is the one where he alone plays), and the hidden player's own clip, which
/// his body does not show, poses nobody.
#[test]
fn each_character_is_posed_by_his_own_play_beside_a_hidden_one() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut r = WorldRenderer::new(device, queue);
    r.provide_asset(ASSET, rifle());
    let (w, [player, second, third]) = soldiers();
    r.set_hidden_character(Some(player));
    assert_eq!(r.sync(&w, None), vec![format!("Model `{ASSET}`: {DRY}")]);
    // In front of each, 3 m away, at the height of the slide on his body (1.15 m): his
    // neighbour is out of the view, his neighbour's shadow too.
    let face = |x: f64| Camera {
        position: [x, 1.15, 3.0],
        target: [x, 1.15, 0.0],
        fov_y_deg: 60.0,
    };
    let (on_second, on_third) = (face(5.0), face(10.0));
    let (rest_second, rest_third) = (
        picture(&mut r, on_second, 0.0),
        picture(&mut r, on_third, 0.0),
    );
    let play = |r: &mut WorldRenderer, entity: EntityId, clip: &str, start_s: f64| {
        assert!(r.playback_mut_for_test().play(Play {
            entity,
            clip: Clip::named(clip),
            fit_s: None,
            start_s,
            looped: false,
        }));
    };

    // Both play, each at his own time: each slide is out, Second's all the way.
    play(&mut r, second, "reload", 10.0 - 0.1);
    play(&mut r, third, "reload", 10.0 - 0.05);
    let both = |r: &mut WorldRenderer| (picture(r, on_second, 10.0), picture(r, on_third, 10.0));
    let (both_second, both_third) = both(&mut r);
    assert!(
        differing(&both_second, &rest_second) > 20,
        "Second's own play poses Second"
    );
    assert!(
        differing(&both_third, &rest_third) > 20,
        "Third's own play poses Third"
    );
    // Each by his own play at his own time, not by the other's: the same pictures as where
    // he alone plays.
    r.playback_mut_for_test().clear();
    play(&mut r, second, "reload", 10.0 - 0.1);
    assert_eq!(
        differing(&picture(&mut r, on_second, 10.0), &both_second),
        0
    );
    r.playback_mut_for_test().clear();
    play(&mut r, third, "reload", 10.0 - 0.05);
    assert_eq!(differing(&picture(&mut r, on_third, 10.0), &both_third), 0);
    // The player's own clip, near its top 24 ms in: his body is not drawn, and it poses
    // nobody else.
    r.playback_mut_for_test().clear();
    play(&mut r, player, "fire", 10.0 - 0.024);
    assert_eq!(
        differing(&picture(&mut r, on_second, 10.0), &rest_second),
        0,
        "the hidden player's clip does not reach Second"
    );
    assert_eq!(
        differing(&picture(&mut r, on_third, 10.0), &rest_third),
        0,
        "the hidden player's clip does not reach Third"
    );
    // Over, all is at rest again.
    r.playback_mut_for_test().clear();
    let (after_second, after_third) = both(&mut r);
    assert_eq!(differing(&after_second, &rest_second), 0);
    assert_eq!(differing(&after_third, &rest_third), 0);
}

// ------------------------------------------------------------------ the file, on the CPU

/// The animation is read as the file stores it: the clips, the nodes, and which triangles
/// move with which node; a broken channel is dropped with a sentence.
#[test]
fn a_files_animation_is_read_and_its_movers_named() {
    let data = model::parse(&rifle(), &|_: &str| None).unwrap();
    assert_eq!(
        data.prims.len(),
        2,
        "the body at rest, the slide that moves"
    );
    let mut movers: Vec<Option<usize>> = data.prims.iter().map(|p| p.mover).collect();
    movers.sort_unstable();
    assert_eq!(
        movers,
        [None, Some(2)],
        "the body at rest, the slide that moves"
    );
    let animation = data.animation.as_ref().expect("an animation");
    assert_eq!(animation.rig.rest.len(), 3);
    assert_eq!(animation.rig.parents, vec![None, Some(0), Some(0)]);
    let names: Vec<&str> = animation.clips.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["fire", "reload"], "the broken `dry` is dropped");
    assert_eq!(
        (animation.clip("fire"), animation.clip("dry")),
        (Some(0), None)
    );
    assert_eq!(animation.clips[0].duration, 0.1);
    assert_eq!(animation.animated.iter().copied().collect::<Vec<_>>(), [2]);
    assert_eq!(animation.mover_of(2), Some(2));
    assert_eq!(animation.mover_of(1), None, "the body does not move");
    assert_eq!(animation.mover_of(9), None, "a node beyond the file");
    assert_eq!(data.warnings, vec![DRY.to_string()], "said once");
    // A model without animation has none, and nothing is said.
    let plain = model::parse(
        include_bytes!("../../../examples/assets-demo/assets/models/crate.glb"),
        &|_: &str| None,
    )
    .unwrap();
    assert!(plain.animation.is_none() && plain.warnings.is_empty());
    assert!(plain.prims.iter().all(|p| p.mover.is_none()));
}

/// A node a mount hides is nobody's mover: hidden, its triangles are not read at any level of
/// detail, animated or not (`fix/model-nodes`), while the file's animation is read as the file
/// has it.
#[test]
fn a_hidden_node_is_nobodys_mover() {
    let data = model::parse_hidden(&rifle(), &|_: &str| None, &["slide".to_string()]).unwrap();
    assert_eq!(data.prims.len(), 1, "the body only: the slide is left out");
    assert!(
        data.prims.iter().all(|p| p.mover.is_none()),
        "{:?}",
        data.prims.iter().map(|p| p.mover).collect::<Vec<_>>()
    );
    // The rig and the clips are the file's, whatever is hidden.
    let animation = data.animation.as_ref().expect("an animation");
    assert_eq!(animation.rig.rest.len(), 3);
    assert_eq!(animation.mover_of(2), Some(2));
    let names: Vec<&str> = animation.clips.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["fire", "reload"]);
    // The body hidden: the slide is what is left, and moves.
    let data = model::parse_hidden(&rifle(), &|_: &str| None, &["body".to_string()]).unwrap();
    let movers: Vec<Option<usize>> = data.prims.iter().map(|p| p.mover).collect();
    assert_eq!(movers, [Some(2)], "the slide alone, with its mover");
}

/// A measurement, not a gate: a live frame while a clip plays against one at rest, on a town
/// of 400 boxes beside the rifles. VisionCraft drops its shadow caches whenever an instance
/// moved (`set_instance`), so a playing clip redraws every cascade each frame; GameCraft's
/// `aim` hands the shadow distance over every frame, which drops them anyway, so both frames
/// draw the same. Run with `--ignored --nocapture`.
#[test]
#[ignore = "a measurement: run with --ignored --nocapture"]
fn a_frame_with_a_play_draws_what_a_frame_at_rest_draws() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut r = WorldRenderer::new(device.clone(), queue.clone());
    r.provide_asset(ASSET, rifle());
    let (mut w, a, _b) = world();
    for i in 0..400 {
        w.add_entity(EntityDraft {
            name: format!("Box {i}"),
            position: [(i % 20) as f64 * 8.0, 0.0, 40.0 + (i / 20) as f64 * 8.0],
            components: vec![Component::Shape(gamecraft_world::Shape {
                visible: true,
                kind: gamecraft_world::ShapeKind::Box,
                size: [4.0, 3.0, 4.0],
                color: [0.7, 0.6, 0.5],
                solid: true,
                ..gamecraft_world::Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    }
    assert_eq!(r.sync(&w, None), vec![format!("Model `{ASSET}`: {DRY}")]);
    r.set_quality(Quality::High);
    r.resize(1280, 720);
    let target = device
        .create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 1280,
                height: 720,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&Default::default());
    let camera = Camera {
        position: [80.0, 30.0, -60.0],
        target: [80.0, 0.0, 80.0],
        fov_y_deg: 60.0,
    };
    // A looped play for the measurement: `Playback` takes one, the window's shots never do.
    r.playback_mut_for_test().play(Play {
        entity: a,
        clip: Clip::named("fire"),
        start_s: 0.0,
        fit_s: None,
        looped: true,
    });
    type Passes = Vec<(&'static str, u32)>;
    let frame = |r: &mut WorldRenderer, time_s: f64| -> (Passes, Passes, f64) {
        let mut encoder = device.create_command_encoder(&Default::default());
        let clock = std::time::Instant::now();
        r.draw(&camera, time_s, &target, &mut encoder).unwrap();
        let ms = clock.elapsed().as_secs_f64() * 1e3;
        (r.frame_pass_draws(), r.frame_pass_calls(), ms)
    };
    for _ in 0..3 {
        frame(&mut r, 1.0);
    }
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let (mut draws, mut calls, mut playing_ms) = (Vec::new(), Vec::new(), 0.0);
    for k in 0..10 {
        let (d, c, ms) = frame(&mut r, 10.0 + k as f64 * 0.017);
        draws = d;
        calls = c;
        playing_ms += ms;
    }
    println!(
        "PLAYING draws {:?}, calls {:?}, draw {:.2} ms a frame",
        draws,
        calls,
        playing_ms / 10.0
    );
    r.release_world();
    assert_eq!(r.sync(&w, None), vec![format!("Model `{ASSET}`: {DRY}")]);
    for _ in 0..3 {
        frame(&mut r, 1.0);
    }
    let (mut rest_draws, mut rest_calls, mut rest_ms) = (Vec::new(), Vec::new(), 0.0);
    for k in 0..10 {
        let (d, c, ms) = frame(&mut r, 10.0 + k as f64 * 0.017);
        rest_draws = d;
        rest_calls = c;
        rest_ms += ms;
    }
    println!(
        "AT REST draws {:?}, calls {:?}, draw {:.2} ms a frame",
        rest_draws,
        rest_calls,
        rest_ms / 10.0
    );
    assert_eq!(draws, rest_draws, "a play draws no extra cascade");
    assert_eq!(calls, rest_calls);
}
