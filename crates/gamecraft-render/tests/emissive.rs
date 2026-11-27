//! A model entity's `emissive` override on a real GPU: every material of that one instance
//! glows with the given colour and strength, where the same asset on the entity beside it
//! stays as dark as its file says. Read from the pixels of a picture at night, with no terrain
//! (the ground plane only). The GPU test skips without an adapter (and fails with
//! `GAMECRAFT_REQUIRE_GPU=1`). The model is built in the test: a unit cube with one dark
//! material.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, headless_gpu};
use gamecraft_world::{Component, EntityDraft, World};
use serde_json::json;
use std::sync::{Mutex, MutexGuard, OnceLock};

const BOX: &str = "models/box.glb";
/// A dark material: 5 % grey, no light of its own.
const DARK: [f64; 4] = [0.05, 0.05, 0.05, 1.0];

/// Corner `corner` (0 to 5) of side `face` of the unit cube standing on y = 0 and centred on
/// x and z, counter-clockwise from outside.
fn corner(face: usize, corner: usize) -> [f32; 3] {
    let (axis, sign) = [
        (0, 0.0f32),
        (0, 1.0),
        (1, 0.0),
        (1, 1.0),
        (2, 0.0),
        (2, 1.0),
    ][face];
    let (a, c) = match axis {
        0 => (1, 2),
        1 => (2, 0),
        _ => (0, 1),
    };
    let (u, v) = [
        (0.0, 0.0),
        (1.0, 0.0),
        (1.0, 1.0),
        (0.0, 0.0),
        (0.0, 1.0),
        (1.0, 1.0),
    ][corner];
    let mut p = [0.0; 3];
    p[axis] = sign;
    p[a] = u;
    p[c] = v;
    p[0] -= 0.5;
    p[2] -= 0.5;
    p
}

/// A GLB of the unit cube with one material: `base` as its colour, and `emissive` as its
/// emissive colour when given (`KHR_materials_emissive_strength` 1).
fn cube_glb(base: [f64; 4], emissive: Option<[f64; 3]>) -> Vec<u8> {
    let mut bin = Vec::new();
    for face in 0..6 {
        for k in 0..6 {
            for v in corner(face, k) {
                bin.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    let mut material = json!({
        "pbrMetallicRoughness": {"baseColorFactor": base, "metallicFactor": 0.0, "roughnessFactor": 0.9},
    });
    if let Some(emissive) = emissive {
        material["emissiveFactor"] = json!(emissive);
    }
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "Box", "mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "material": 0}]}],
        "materials": [material],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": bin.len()}],
        "accessors": [{
            "bufferView": 0, "componentType": 5126, "count": 36, "type": "VEC3",
            "min": [-0.5, 0.0, -0.5], "max": [0.5, 1.0, 0.5],
        }],
    });
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

static SERIAL: Mutex<()> = Mutex::new(());

fn renderer() -> Option<(MutexGuard<'static, ()>, WorldRenderer)> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some((guard, WorldRenderer::new(device.clone(), queue.clone()))),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

/// The camera: 5.5 m in front of the origin, a little above, looking at the cubes.
const CAMERA: Camera = Camera {
    position: [0.0, 1.2, 5.5],
    target: [0.0, 0.5, 0.0],
    fov_y_deg: 50.0,
};

fn picture(r: &mut WorldRenderer) -> Picture {
    r.render(&PictureRequest {
        width: 320,
        height: 240,
        camera: CAMERA,
        time_s: 0.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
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

/// A world at midnight without terrain, with two boxes of the same dark asset: `Plain` on
/// the left and `Lit` on the right, the second with the override.
fn world(emissive: serde_json::Value) -> World {
    let mut w = World::new("glow", 1);
    w.environment.time_of_day_h = 0.0;
    for (name, x, emissive) in [("Plain", -1.5, json!(null)), ("Lit", 1.5, emissive)] {
        let mut component = json!({"type": "model", "asset": BOX});
        if !emissive.is_null() {
            component["emissive"] = emissive;
        }
        let component: Component = serde_json::from_value(component).unwrap();
        w.add_entity(EntityDraft {
            name: name.into(),
            position: [x, 0.0, 0.0],
            components: vec![component],
            ..EntityDraft::default()
        })
        .unwrap();
    }
    w
}

#[test]
fn an_entity_with_an_emissive_override_glows_where_the_same_asset_stays_dark() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    r.provide_asset(BOX, cube_glb(DARK, None));
    // Where the cubes land in the picture: left and right of the centre, at its height.
    let (left, right) = ((90, 120), (230, 120));
    let glow = json!({"color": [1.0, 0.5, 0.25], "strength": 30.0});
    assert_eq!(r.sync(&world(glow.clone()), None), Vec::<String>::new());
    let p = picture(&mut r);
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    // The override is its own item: two rows of the one asset.
    assert_eq!(
        p.stats.models.iter().filter(|m| m.asset == BOX).count(),
        2,
        "{:?}",
        p.stats.models
    );
    let (dark, lit) = (
        mean_around(&p, left.0, left.1, 10),
        mean_around(&p, right.0, right.1, 10),
    );
    assert!(
        luma(lit) > 4.0 * luma(dark) + 60.0,
        "the lit cube {lit:?} against the plain one {dark:?}"
    );
    // Nothing in the file's material to begin with: without the override the cube that glowed
    // is dark again, a third of its glow at most.
    assert_eq!(r.sync(&world(json!(null)), None), Vec::<String>::new());
    let p = picture(&mut r);
    let b = mean_around(&p, right.0, right.1, 10);
    assert!(
        luma(b) * 3.0 < luma(lit),
        "no glow of its own: {b:?}, where it glowed {lit:?}"
    );
}
