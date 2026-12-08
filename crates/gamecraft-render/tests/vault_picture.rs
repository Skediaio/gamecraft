//! The window's first-person view of a vault, on a real GPU (`docs/design/vault.md`): before
//! the press the character stands 0.6 m before a 1 m wall with its rifle at the hip, looking
//! down at it; one tick into the crossing the eye is on the arc, 0.25 m over the wall's top
//! and just before its near side, looking steeply down: the wall's top is under the eye and
//! the ground beyond it fills the view, and the weapon is lowered out of it (its drop and its
//! muzzle coming down are `held.rs`'s own test). The pictures are written to
//! `out/render-vault-*.png`. The eye of the second picture is where the simulation puts it at
//! that tick (the numbers of the design: the take-off ends at the peak; the crossing goes on
//! at an even pace). The GPU test skips without an adapter (and fails with
//! `GAMECRAFT_REQUIRE_GPU=1`). The models are built in the test.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_math::Portable;
use gamecraft_render::held::Held;
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::attachments::Attachment;
use gamecraft_world::held::HeldModels;
use gamecraft_world::{
    Component, EntityDraft, Model, Shape, ShapeKind, Terrain, TerrainSource, World,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());

fn renderer() -> Option<(MutexGuard<'static, ()>, WorldRenderer)> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some((
            guard,
            WorldRenderer::new_for_stills(device.clone(), queue.clone()),
        )),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

const BODY: [f64; 3] = [0.25, 0.35, 0.2];
const GUN: [f64; 3] = [0.16, 0.16, 0.17];
/// Brick red, so it is told from the ground in the pictures: as a shape's colour (f32).
const WALL: [f32; 3] = [0.62, 0.22, 0.16];
/// The character's eye height, as the world says of it.
const EYE_M: f64 = 1.65;
/// Where the feet are one tick into the crossing of the vault of this wall (the design's
/// numbers: the peak is 0.25 m over the top).
const OVER: [f64; 3] = [0.0, 1.25, -0.327];
const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;

/// Whether a pixel is brick red: far more red than green and blue (the light changes its
/// brightness, not that).
fn brick(c: [f64; 3]) -> bool {
    c[0] > c[1] + 0.15 && c[0] > c[2] + 0.2
}

/// The 36 corners of a unit cube standing on the origin, centred on x and z.
fn cube() -> Vec<[f32; 3]> {
    let mut out = Vec::new();
    for (axis, sign) in [(0, 0.0), (0, 1.0), (1, 0.0), (1, 1.0), (2, 0.0), (2, 1.0)] {
        let (a, b) = match axis {
            0 => (1, 2),
            1 => (2, 0),
            _ => (0, 1),
        };
        let corner = |u: f32, v: f32| {
            let mut p = [0.0; 3];
            p[axis] = sign;
            p[a] = u;
            p[b] = v;
            p
        };
        let (c00, c10, c11, c01) = (
            corner(0.0, 0.0),
            corner(1.0, 0.0),
            corner(1.0, 1.0),
            corner(0.0, 1.0),
        );
        let quad = if sign == 1.0 {
            [c00, c10, c11, c00, c11, c01]
        } else {
            [c00, c11, c10, c00, c01, c11]
        };
        out.extend(quad);
    }
    out.iter_mut().for_each(|p| {
        p[0] -= 0.5;
        p[2] -= 0.5;
    });
    out
}

/// One node of a test model: its name, where its base is, the cube it draws (size and
/// colour) or nothing (a socket), and its `extras`.
type Node<'a> = (
    &'a str,
    [f64; 3],
    Option<([f64; 3], [f64; 3])>,
    Option<Value>,
);

/// A model of cubes: each node is a unit cube scaled to its size with its base where it is
/// put, in its colour. A GLB with one mesh and one material per cube.
fn glb(parts: &[Node<'_>]) -> Vec<u8> {
    let corners = cube();
    let mut bin = Vec::new();
    for p in &corners {
        for v in p {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let count = corners.len();
    let mut materials = Vec::new();
    let mut meshes = Vec::new();
    let mut nodes = Vec::new();
    for (name, at, solid, extras) in parts {
        let mut node = json!({"name": name, "translation": at});
        if let Some((size, color)) = solid {
            node["scale"] = json!(size);
            let material = materials.len();
            materials.push(json!({
                "name": format!("m{material}"),
                "pbrMetallicRoughness": {
                    "baseColorFactor": [color[0], color[1], color[2], 1.0],
                    "metallicFactor": 0.0,
                    "roughnessFactor": 0.9,
                },
            }));
            meshes.push(json!({"primitives": [{
                "attributes": {"POSITION": 0}, "material": material}]}));
            node["mesh"] = json!(meshes.len() - 1);
        }
        if let Some(extras) = extras {
            node["extras"] = extras.clone();
        }
        nodes.push(node);
    }
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": (0..nodes.len()).collect::<Vec<_>>()}],
        "nodes": nodes,
        "meshes": meshes,
        "materials": materials,
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": bin.len()}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": count, "type": "VEC3",
                       "min": [-0.5, 0.0, -0.5], "max": [0.5, 1.0, 0.5]}],
    });
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// A soldier 1.8 m tall with `socket_rifle` at its chest.
fn soldier() -> Vec<u8> {
    glb(&[
        ("body", [0.0, 0.0, 0.0], Some(([0.5, 1.8, 0.3], BODY)), None),
        ("socket_rifle", [0.0, 1.5, -0.1], None, None),
    ])
}

/// A rifle in the glTF axes (forward -Z) on the default hold: a receiver, a barrel and a
/// stock.
fn rifle() -> Vec<u8> {
    glb(&[
        (
            "receiver",
            [0.0, 0.017, -0.1],
            Some(([0.05, 0.07, 0.5], GUN)),
            None,
        ),
        (
            "barrel",
            [0.0, 0.042, -0.425],
            Some(([0.02, 0.02, 0.15], GUN)),
            None,
        ),
        (
            "stock",
            [0.0, 0.02, 0.205],
            Some(([0.04, 0.05, 0.11], GUN)),
            None,
        ),
    ])
}

/// A flat range at 2 pm with a soldier carrying the rifle at the origin and a wall 1 m high
/// and 0.2 m thick, its near face 0.6 m ahead of it.
fn world() -> (World, gamecraft_world::HeightField) {
    let mut world = World::new("vault", 1);
    let terrain = Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 14.0;
    let mut sockets = BTreeMap::new();
    let mut held = HeldModels::new();
    for (path, bytes) in [
        ("models/soldier.glb", soldier()),
        ("models/rifle.glb", rifle()),
    ] {
        let summary = gamecraft_project::inspect(&bytes, &|_: &str| None).unwrap();
        assert!(summary.warnings().is_empty(), "{:?}", summary.warnings());
        sockets.insert(path.to_string(), summary.sockets.clone());
        if !summary.held.is_empty() {
            held.insert(path.to_string(), summary.held);
        }
    }
    world.set_model_sockets(sockets);
    world.set_model_holds(held);
    world
        .add_entity(EntityDraft {
            name: "Walker".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Character(gamecraft_world::Character {
                    eye_height_m: EYE_M,
                    ..Default::default()
                }),
                Component::Model(Model {
                    attachments: vec![Attachment::new("rifle", "models/rifle.glb")],
                    ..Model::of("models/soldier.glb")
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    world
        .add_entity(EntityDraft {
            name: "Wall".into(),
            position: [0.0, 0.0, -0.7],
            components: vec![Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [4.0, 1.0, 0.2],
                color: WALL,
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf)
}

fn save(name: &str, p: &Picture) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../out"),
        PathBuf::from,
    );
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

fn pixel(p: &Picture, x: u32, y: u32) -> [f64; 3] {
    let i = ((y * p.width + x) * 4) as usize;
    [p.rgba[i], p.rgba[i + 1], p.rgba[i + 2]].map(|v| f64::from(v) / 255.0)
}

/// The view from `eye`, facing north, tilted down by `pitch_deg`.
fn camera(eye: [f64; 3], pitch_deg: f64) -> Camera {
    let (sin, cos) = gamecraft_math::deg_to_rad(pitch_deg).psin_cos();
    Camera {
        position: eye,
        target: [eye[0], eye[1] - 10.0 * sin, eye[2] - 10.0 * cos],
        fov_y_deg: 70.0,
    }
}

#[test]
fn a_vault_is_seen_from_the_arc_with_the_weapon_lowered() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    r.provide_asset("models/soldier.glb", soldier());
    r.provide_asset("models/rifle.glb", rifle());
    let (mut world, hf) = world();
    let walker = world.entities().next().unwrap().id;
    r.set_followed_character(Some(walker));
    r.set_hidden_character(Some(walker));
    r.sync(&world, Some(&hf));
    let shoot = |r: &mut WorldRenderer, camera: Camera| {
        r.render(&PictureRequest {
            width: WIDTH,
            height: HEIGHT,
            camera,
            time_s: 0.0,
            shadow_filter: None,
            exposure: None,
        })
        .unwrap()
    };
    let left = WIDTH / 2 - 150;

    // Before the press: the eyes at 1.65 m, 0.6 m from the wall, looking down at it; the
    // rifle at the hip. The wall is the lower part of the view, left of the weapon.
    r.set_held(Some(Held::HIP));
    let before = shoot(&mut r, camera([0.0, EYE_M, 0.0], 35.0));
    save("render-vault-before.png", &before);
    assert!(
        brick(pixel(&before, left, HEIGHT * 4 / 5)),
        "the wall is ahead: {:?}",
        pixel(&before, left, HEIGHT * 4 / 5)
    );

    // One tick into the crossing: the feet at the peak, 0.25 m over the top, the eye 2.9 m
    // up over the wall's near side. Looking steeply down, the wall's top is right under the
    // eye and the ground beyond it fills the view; the weapon is lowered out of it.
    world.entity_mut(walker).unwrap().position = OVER;
    r.sync(&world, Some(&hf));
    let eye = [OVER[0], OVER[1] + EYE_M, OVER[2]];
    r.set_held(Some(Held {
        lower: 1.0,
        ..Held::HIP
    }));
    let over = shoot(&mut r, camera(eye, 50.0));
    save("render-vault-over.png", &over);
    assert!(
        brick(pixel(&over, left, HEIGHT * 19 / 20)),
        "the wall's top is under the eye: {:?}",
        pixel(&over, left, HEIGHT * 19 / 20)
    );
    assert!(
        !brick(pixel(&over, left, HEIGHT * 4 / 5)),
        "and the ground beyond it is in view: {:?}",
        pixel(&over, left, HEIGHT * 4 / 5)
    );
}
