//! The mannequin of `examples/characters/mannequin.glb` as a skinned model, and the models
//! built on its skeleton: the skinned plank and its rigid twin, garments and a helmet, a box
//! body, an animated helmet; a flat overcast world; pictures compared by pixel counts and the
//! mask of a body in one. Shared by the `skinned_*` tests of `crates/gamecraft-render/tests`
//! (`skinned_parse.rs`, `skinned_poses.rs`, `skinned_gear.rs`, `skinned_clips.rs`; until
//! 2026-12-06 one file, `skinned.rs`). The models are built in code, except the mannequin
//! (`tools/characters/mannequin.py`). With the adapter of [`gpu`]: a test that draws takes it
//! and keeps the guard for its whole life, so the tests of a binary draw one at a time; it is
//! `None` without an adapter (and panics with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use super::glb::{accessor, box_mesh};
use gamecraft_project::model::split_glb;
use gamecraft_project::textures::pack_glb;
use gamecraft_render::model::{self, ModelData};
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, headless_gpu};
use gamecraft_world::{Character, Component, EntityDraft, Model, ModelCollider, World};
use glam::Mat4;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};
pub const BODY: &str = "characters/mannequin.glb";

/// What the mannequin's file says of itself at load: nothing, since it has every clip of the
/// locomotion graph (`idle`, `walk`, `run`, `crouch_idle`, `crouch_walk` since 2026-12-03,
/// `prone_idle` and `crawl` since 2026-12-04; until then it said two fallbacks, the prone
/// states falling back to the stance pose). `prefix` is what a sync puts before a model's
/// sentences.
pub fn prone_fallbacks(_prefix: &str) -> Vec<String> {
    Vec::new()
}

/// What a sync says of the mannequin: nothing.
pub fn body_problems() -> Vec<String> {
    prone_fallbacks(&format!("Model `{BODY}`: "))
}

pub const PLANK: &str = "models/plank.glb";

pub const RIGID: &str = "models/plank-rigid.glb";

pub const ARMATURE: usize = 0;

pub const JOINT_A: usize = 1;

pub const JOINT_B: usize = 2;

const PLANK_NODE: usize = 3;

const U16: u32 = 5123;

pub const F32: u32 = 5126;

/// The identity matrix, column-major.
pub fn identity() -> [f64; 16] {
    [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]
}

/// A translation, column-major.
pub fn moved(x: f64, y: f64, z: f64) -> [f64; 16] {
    let mut m = identity();
    m[12] = x;
    m[13] = y;
    m[14] = z;
    m
}

/// The corners of the plank, where the file has them.
pub const CORNERS: [[f32; 3]; 8] = [
    [0.0, 0.0, 0.0],
    [2.0, 0.0, 0.0],
    [2.0, 0.2, 0.0],
    [0.0, 0.2, 0.0],
    [0.0, 0.0, 0.1],
    [2.0, 0.0, 0.1],
    [2.0, 0.2, 0.1],
    [0.0, 0.2, 0.1],
];

/// The triangles of the plank over its eight corners.
const FACES: [usize; 36] = [
    0, 1, 5, 0, 5, 4, // bottom
    3, 7, 6, 3, 6, 2, // top
    0, 3, 2, 0, 2, 1, // front
    4, 5, 6, 4, 6, 7, // back
    0, 4, 7, 0, 7, 3, // left
    1, 2, 6, 1, 6, 5, // right
];

fn f32s(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn u16s(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

pub fn matrices(ms: &[[f64; 16]]) -> Vec<u8> {
    f32s(&ms.iter().flatten().map(|&v| v as f32).collect::<Vec<_>>())
}

/// A plank from the origin to (2, 0.2, 0.1): eight corners shared by twelve triangles, bound to
/// two joints by linear weights (x = 0 hangs on joint A alone, x = 2 three quarters on joint
/// B). The inverse bind matrices are the inverses of the joints' rest transforms, as a usual
/// export gives them: the bind pose is the rest pose. One plain material.
pub fn plank(node: Value, ibm: &[[f64; 16]]) -> Vec<u8> {
    let mut bin: Vec<u8> = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let mut accessor =
        |component: u32, kind: &str, count: usize, bytes: &[u8], bounds: Option<Value>| -> usize {
            let offset = bin.len();
            bin.extend_from_slice(bytes);
            views.push(json!({"buffer": 0, "byteOffset": offset, "byteLength": bytes.len()}));
            let mut a = json!({
                "bufferView": views.len() - 1,
                "componentType": component,
                "count": count,
                "type": kind,
            });
            if let Some(minmax) = bounds {
                a["min"] = minmax[0].clone();
                a["max"] = minmax[1].clone();
            }
            accessors.push(a);
            accessors.len() - 1
        };
    let mut positions = Vec::new();
    let mut joints = Vec::new();
    let mut weights = Vec::new();
    for c in CORNERS {
        positions.extend_from_slice(&c);
        let b = 0.75 * c[0] / 2.0;
        joints.extend_from_slice(&[0, 1, 0, 0]);
        weights.extend_from_slice(&[1.0 - b, b, 0.0, 0.0]);
    }
    let position = accessor(
        F32,
        "VEC3",
        8,
        &f32s(&positions),
        Some(json!([[0.0, 0.0, 0.0], [2.0, 0.2, 0.1]])),
    );
    let joint = accessor(U16, "VEC4", 8, &u16s(&joints), None);
    let weight = accessor(F32, "VEC4", 8, &f32s(&weights), None);
    let faces: Vec<u16> = FACES.iter().map(|&i| i as u16).collect();
    let index = accessor(U16, "SCALAR", 36, &u16s(&faces), None);
    let matrices = accessor(F32, "MAT4", ibm.len(), &matrices(ibm), None);
    let mut doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [ARMATURE]}],
        "nodes": [
            {"name": "Armature", "children": [JOINT_A, JOINT_B, PLANK_NODE]},
            {"name": "joint_a"},
            {"name": "joint_b", "translation": [0.0, 1.0, 0.0]},
            node,
        ],
        "meshes": [{"primitives": [{
            "attributes": {"POSITION": position, "JOINTS_0": joint, "WEIGHTS_0": weight},
            "indices": index,
            "material": 0,
        }]}],
        "materials": [{"name": "wood", "pbrMetallicRoughness": {"baseColorFactor": [0.6, 0.4, 0.2, 1.0]}}],
        "skins": [{
            "name": "PlankSkin",
            "joints": [JOINT_A, JOINT_B],
            "inverseBindMatrices": matrices,
        }],
    });
    if ibm.is_empty() {
        // The rigid twin: no skin at all.
        doc["skins"] = json!([]);
    }
    doc["buffers"] = json!([{"byteLength": bin.len()}]);
    doc["bufferViews"] = json!(views);
    doc["accessors"] = json!(accessors);
    pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// The skinned plank, its mesh node `Plank` under the armature at the origin.
pub fn skinned_plank() -> Vec<u8> {
    plank(
        json!({"name": "Plank", "mesh": 0, "skin": 0}),
        &[identity(), moved(0.0, -1.0, 0.0)],
    )
}

/// The rigid twin of [`skinned_plank`]: the same file with its skin taken out, so the plank is
/// a rigid primitive its node places (at the origin, where the bind pose has it).
pub fn rigid_plank() -> Vec<u8> {
    plank(json!({"name": "Plank", "mesh": 0}), &[])
}

/// A rigid box of `size` metres with its base at the origin, centred on x and z, in a `colour`
/// (sRGB, 0 to 1): a railing, a wall, a stair, a step. One node, no skin, one material.
pub fn rigid_box(size: [f32; 3], colour: [f32; 3]) -> Vec<u8> {
    let [w, h, d] = size;
    let (x0, x1, z0, z1) = (-0.5 * w, 0.5 * w, -0.5 * d, 0.5 * d);
    let corners: [[f32; 3]; 8] = [
        [x0, 0.0, z0],
        [x1, 0.0, z0],
        [x1, h, z0],
        [x0, h, z0],
        [x0, 0.0, z1],
        [x1, 0.0, z1],
        [x1, h, z1],
        [x0, h, z1],
    ];
    rigid_of(&corners, colour, "Box")
}

/// A rigid wedge of `size` metres with its base at the origin: a slope that rises along +x from
/// the ground at `x0` to `h` at `x1`, as wide as `size.z` and as long as `size.x`.
pub fn rigid_wedge(size: [f32; 3], colour: [f32; 3]) -> Vec<u8> {
    let [w, h, d] = size;
    let (x0, x1, z0, z1) = (-0.5 * w, 0.5 * w, -0.5 * d, 0.5 * d);
    // The four low corners and the two high ones at x1.
    let corners: [[f32; 3]; 8] = [
        [x0, 0.0, z0],
        [x1, 0.0, z0],
        [x1, h, z0],
        [x0, 0.0, z0],
        [x0, 0.0, z1],
        [x1, 0.0, z1],
        [x1, h, z1],
        [x0, 0.0, z1],
    ];
    rigid_of(&corners, colour, "Wedge")
}

/// One rigid mesh over eight corners, with the plank's faces.
fn rigid_of(corners: &[[f32; 3]; 8], colour: [f32; 3], name: &str) -> Vec<u8> {
    let mut bin: Vec<u8> = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let mut accessor =
        |component: u32, kind: &str, count: usize, bytes: &[u8], bounds: Option<Value>| -> usize {
            let offset = bin.len();
            bin.extend_from_slice(bytes);
            views.push(json!({"buffer": 0, "byteOffset": offset, "byteLength": bytes.len()}));
            let mut a = json!({
                "bufferView": views.len() - 1,
                "componentType": component,
                "count": count,
                "type": kind,
            });
            if let Some(minmax) = bounds {
                a["min"] = minmax[0].clone();
                a["max"] = minmax[1].clone();
            }
            accessors.push(a);
            accessors.len() - 1
        };
    let positions: Vec<f32> = corners.iter().flat_map(|c| c.iter().copied()).collect();
    let lo = [
        corners.iter().map(|c| c[0]).fold(f32::INFINITY, f32::min),
        corners.iter().map(|c| c[1]).fold(f32::INFINITY, f32::min),
        corners.iter().map(|c| c[2]).fold(f32::INFINITY, f32::min),
    ];
    let hi = [
        corners
            .iter()
            .map(|c| c[0])
            .fold(f32::NEG_INFINITY, f32::max),
        corners
            .iter()
            .map(|c| c[1])
            .fold(f32::NEG_INFINITY, f32::max),
        corners
            .iter()
            .map(|c| c[2])
            .fold(f32::NEG_INFINITY, f32::max),
    ];
    let position = accessor(F32, "VEC3", 8, &f32s(&positions), Some(json!([lo, hi])));
    let faces: Vec<u16> = FACES.iter().map(|&i| i as u16).collect();
    let index = accessor(U16, "SCALAR", 36, &u16s(&faces), None);
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": name, "mesh": 0}],
        "meshes": [{"primitives": [{
            "attributes": {"POSITION": position},
            "indices": index,
            "material": 0,
        }]}],
        "materials": [{"name": name, "pbrMetallicRoughness": {
            "baseColorFactor": [colour[0], colour[1], colour[2], 1.0]}}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": views,
        "accessors": accessors,
    });
    pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// A garment skinned on the mannequin's skeleton: the body's joints, skin and sockets, with
/// one olive box of its own over the chest, bound to `spine_03` alone (the body's region
/// meshes are left out). It declares that it hides the wearer's torso.
pub fn vest() -> Vec<u8> {
    let bytes = body();
    let (text, bin) = split_glb(&bytes).unwrap();
    let mut bin = bin.unwrap().to_vec();
    let mut doc: Value = serde_json::from_slice(text).unwrap();
    let spine = doc["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .position(|n| n["name"] == "spine_03")
        .unwrap() as u16;
    doc["animations"] = json!([]);
    doc["meshes"] = json!([]);
    // The body's region nodes go (they show the meshes that are no more): the joints and the
    // sockets stay.
    doc["nodes"].as_array_mut().unwrap().truncate(74 + 8);
    let mesh = box_mesh(
        &mut doc,
        &mut bin,
        "vest",
        ([-0.27, 1.0, -0.21], [0.27, 1.52, 0.12], [0.0; 3]),
        (Some(spine), [0.3, 0.35, 0.2]),
    );
    let node = doc["nodes"].as_array().unwrap().len();
    doc["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "vest", "mesh": mesh, "skin": 0}));
    doc["scenes"][0]["nodes"] = json!([0, node]);
    doc["asset"]["extras"] = json!({"gamecraft": {"gear": {"hides": ["body_torso"]}}});
    // The buffer grew with the vest's accessors.
    doc["buffers"] = json!([{"byteLength": bin.len()}]);
    pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// A garment skinned on the mannequin's skeleton in two primitives under two materials: the
/// vest's box over the chest, bound to `spine_03`, and a belt over the pelvis, bound to
/// `pelvis`. Two items of one skin. It declares that it hides the wearer's torso.
pub fn coat() -> Vec<u8> {
    let bytes = body();
    let (text, bin) = split_glb(&bytes).unwrap();
    let mut bin = bin.unwrap().to_vec();
    let mut doc: Value = serde_json::from_slice(text).unwrap();
    let joints = doc["nodes"].as_array().unwrap();
    let joint = |name: &str| joints.iter().position(|n| n["name"] == name).unwrap() as u16;
    let spine = joint("spine_03");
    let pelvis = joint("pelvis");
    doc["animations"] = json!([]);
    doc["meshes"] = json!([]);
    // The body's region nodes go (they show the meshes that are no more): the joints and the
    // sockets stay.
    doc["nodes"].as_array_mut().unwrap().truncate(74 + 8);
    let vest = box_mesh(
        &mut doc,
        &mut bin,
        "coat",
        ([-0.27, 1.0, -0.21], [0.27, 1.52, 0.12], [0.0; 3]),
        (Some(spine), [0.3, 0.35, 0.2]),
    );
    let belt = box_mesh(
        &mut doc,
        &mut bin,
        "belt",
        ([-0.31, 0.95, -0.2], [0.31, 1.08, 0.12], [0.0; 3]),
        (Some(pelvis), [0.1, 0.1, 0.1]),
    );
    let node = doc["nodes"].as_array().unwrap().len();
    doc["nodes"].as_array_mut().unwrap().push(json!({
        "name": "coat", "mesh": vest, "skin": 0
    }));
    doc["nodes"].as_array_mut().unwrap().push(json!({
        "name": "belt", "mesh": belt, "skin": 0
    }));
    doc["scenes"][0]["nodes"] = json!([0, node, node + 1]);
    doc["asset"]["extras"] = json!({"gamecraft": {"gear": {"hides": ["body_torso"]}}});
    // The buffer grew with the two accessors.
    doc["buffers"] = json!([{"byteLength": bin.len()}]);
    pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// A rigid helmet: a dark box over the crown of the head, its origin the crown (where the
/// body's `socket_head` is), to mount on `socket_head`.
pub fn helmet() -> Vec<u8> {
    let mut bin = Vec::new();
    let mut doc = json!({"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [], "meshes": [], "materials": [], "bufferViews": [], "accessors": []});
    let mesh = box_mesh(
        &mut doc,
        &mut bin,
        "helmet",
        ([-0.13, 1.74, -0.17], [0.13, 1.96, 0.08], [0.0, 1.8, -0.046]),
        (None, [0.1, 0.1, 0.1]),
    );
    doc["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "helmet", "mesh": mesh}));
    doc["buffers"] = json!([{"byteLength": bin.len()}]);
    pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// A box on the canonical rig, without the body's original meshes.
pub fn box_body() -> Vec<u8> {
    let bytes = body();
    let (text, bin) = split_glb(&bytes).unwrap();
    let mut bin = bin.unwrap().to_vec();
    let mut doc: Value = serde_json::from_slice(text).unwrap();
    let spine = doc["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .position(|n| n["name"] == "spine_03")
        .unwrap() as u16;
    doc["meshes"] = json!([]);
    doc["nodes"].as_array_mut().unwrap().truncate(74 + 8);
    let mesh = box_mesh(
        &mut doc,
        &mut bin,
        "box",
        ([-0.27, 1.1, -0.17], [0.27, 1.52, 0.09], [0.0; 3]),
        (Some(spine), [0.3, 0.35, 0.2]),
    );
    let node = doc["nodes"].as_array().unwrap().len();
    doc["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "box", "mesh": mesh, "skin": 0}));
    doc["scenes"][0]["nodes"] = json!([0, node]);
    doc["buffers"] = json!([{"byteLength": bin.len()}]);
    pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

pub fn animated_helmet() -> Vec<u8> {
    let bytes = helmet();
    let (text, bin) = split_glb(&bytes).unwrap();
    let mut bin = bin.unwrap().to_vec();
    let mut doc: Value = serde_json::from_slice(text).unwrap();
    let times = accessor(&mut doc, &mut bin, "SCALAR", 2, &[0.0, 1.0]);
    doc["accessors"][times]["min"] = json!([0.0]);
    doc["accessors"][times]["max"] = json!([1.0]);
    let motion = accessor(
        &mut doc,
        &mut bin,
        "VEC3",
        2,
        &[0.0, 0.0, 0.0, 0.4, 0.0, 0.0],
    );
    doc["animations"] = json!([
        {"name": "holster", "samplers": [{"input": times, "output": motion}],
         "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}]},
        {"name": "open", "samplers": [{"input": times, "output": motion}],
         "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}]}
    ]);
    doc["buffers"] = json!([{"byteLength": bin.len()}]);
    pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// The same GLB with its animations taken out: skinned, with nothing to pose it.
pub fn without_animations(glb: &[u8]) -> Vec<u8> {
    let (text, bin) = split_glb(glb).unwrap();
    let bin = bin.unwrap_or(&[]);
    let mut doc: Value = serde_json::from_slice(text).unwrap();
    doc["animations"] = json!([]);
    pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(bin)).unwrap()
}

/// The rigid twin of a skinned GLB: the same bytes with every skin taken out and the joints and
/// weights of every primitive dropped, so each skinned mesh is a rigid primitive its node
/// places. For a file whose bind pose is its rest pose and whose skinned nodes stand at the
/// origin (the usual export, the mannequin), it draws where the skinned file does in its bind
/// pose.
pub fn rigid_twin(glb: &[u8]) -> Vec<u8> {
    let (text, bin) = split_glb(glb).unwrap();
    let bin = bin.unwrap_or(&[]);
    let mut doc: Value = serde_json::from_slice(text).unwrap();
    for node in doc["nodes"].as_array_mut().unwrap() {
        node.as_object_mut().unwrap().remove("skin");
    }
    doc["skins"] = json!([]);
    for mesh in doc["meshes"].as_array_mut().unwrap() {
        for prim in mesh["primitives"].as_array_mut().unwrap() {
            let attrs = prim["attributes"].as_object_mut().unwrap();
            attrs.retain(|k, _| !k.starts_with("JOINTS") && !k.starts_with("WEIGHTS"));
        }
    }
    pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(bin)).unwrap()
}

/// The repository's root, from this crate's folder.
fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn body() -> Vec<u8> {
    let path = repo().join("examples/characters/mannequin.glb");
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

pub fn parse(bytes: &[u8]) -> ModelData {
    model::parse(bytes, &|_: &str| None).expect("the model reads")
}

static SERIAL: Mutex<()> = Mutex::new(());
static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();

pub fn gpu() -> Option<(MutexGuard<'static, ()>, WorldRenderer)> {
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

/// Two renderers on one GPU under the one lock, for a test that compares what two hosts draw
/// of the same world: a fresh one and one that has been watching.
pub fn gpu_pair() -> Option<(MutexGuard<'static, ()>, WorldRenderer, WorldRenderer)> {
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some((
            guard,
            WorldRenderer::new_for_stills(device.clone(), queue.clone()),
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

pub fn flat() -> (World, gamecraft_world::HeightField) {
    let mut world = World::new("skin", 1);
    let terrain = gamecraft_world::Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 14.0;
    world.environment.wind_speed_mps = 0.0;
    // Overcast: no sun shadows, so the pixels that differ from an empty world are the body's.
    world.environment.cloud_cover = 1.0;
    (world, hf)
}

pub fn component(asset: &str) -> Component {
    Component::Model(Model {
        asset: asset.into(),
        scale: 1.0,
        solid: false,
        collider: ModelCollider::Box,
        visible: true,
        lod_distances_m: None,
        draw_distance_m: None,
        attachments: Vec::new(),
        wears: Vec::new(),
        emissive: None,
    })
}

/// An entity showing `asset` at the origin: a character (its model drawn by a character item)
/// or a static one.
pub fn add(
    world: &mut World,
    name: &str,
    asset: &str,
    character: bool,
    at: [f64; 3],
) -> gamecraft_world::EntityId {
    let mut components = vec![component(asset)];
    if character {
        components.push(Component::Character(Character::default()));
    }
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components,
            ..EntityDraft::default()
        })
        .unwrap()
}

pub fn picture(r: &mut WorldRenderer, camera: Camera, time_s: f64) -> Picture {
    r.render(&PictureRequest {
        width: 320,
        height: 240,
        camera,
        time_s,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

/// Pixels of `a` that differ from `b` by more than two levels in a channel.
pub fn differing(a: &Picture, b: &Picture) -> usize {
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 2))
        .count()
}

/// A view of what stands at the origin, from its front right (the model faces -Z).
pub fn front() -> Camera {
    Camera {
        position: [-1.6, 1.3, -2.4],
        target: [0.0, 0.9, 0.0],
        fov_y_deg: 60.0,
    }
}

/// A view of the plank at the origin, from above its front.
pub fn above() -> Camera {
    Camera {
        position: [1.0, 2.5, -2.5],
        target: [1.0, 0.0, 0.0],
        fov_y_deg: 60.0,
    }
}

/// The sockets the host measures in a model, by the asset's path.
pub fn measured(
    asset: &str,
    bytes: &[u8],
) -> BTreeMap<String, BTreeMap<String, gamecraft_world::Socket>> {
    let summary = gamecraft_project::inspect(bytes, &|_: &str| None).unwrap();
    [(asset.to_string(), summary.sockets.clone())]
        .into_iter()
        .collect()
}

/// What a picture shows of the body: the pixels that differ from the same picture of an empty
/// world, their count and their box (x0, y0, x1, y1, in pixels; `None` when there are none).
#[derive(Clone, Copy, Debug)]
pub struct Mask {
    pub pixels: usize,
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

impl Mask {
    /// The mask of `p` over `empty`, counting the rows above `above` only: the ground under a
    /// body is shaded by it (the sky's soft shadow, contact shadows), and is no body.
    pub fn of(p: &Picture, empty: &Picture, above: usize) -> Option<Mask> {
        let w = p.width as usize;
        let mut mask = Mask {
            pixels: 0,
            x0: w,
            y0: p.height as usize,
            x1: 0,
            y1: 0,
        };
        for (i, (a, b)) in p
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(empty.rgba.as_chunks::<4>().0)
            .enumerate()
        {
            let (x, y) = (i % w, i / w);
            if y < above && a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 2) {
                mask.pixels += 1;
                mask.x0 = mask.x0.min(x);
                mask.y0 = mask.y0.min(y);
                mask.x1 = mask.x1.max(x);
                mask.y1 = mask.y1.max(y);
            }
        }
        (mask.pixels > 0).then_some(mask)
    }

    pub fn width(&self) -> usize {
        self.x1 - self.x0 + 1
    }

    pub fn height(&self) -> usize {
        self.y1 - self.y0 + 1
    }

    /// How wide the body is in `p` over the rows `rows` (counted against `empty`): the torso
    /// and the head of a standing body, where no ground behind it is in the picture.
    pub fn width_over(p: &Picture, empty: &Picture, rows: std::ops::Range<usize>) -> usize {
        let w = p.width as usize;
        let (mut x0, mut x1) = (w, 0);
        for (i, (a, b)) in p
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(empty.rgba.as_chunks::<4>().0)
            .enumerate()
        {
            let (x, y) = (i % w, i / w);
            if rows.contains(&y) && a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 2) {
                x0 = x0.min(x);
                x1 = x1.max(x);
            }
        }
        x1.saturating_sub(x0) + 1
    }
}

/// A view of what stands at the origin from its left side (the model faces -Z): a standing
/// body is tall and thin in it, a lying one long and flat.
pub fn side() -> Camera {
    Camera {
        position: [-3.4, 0.9, 0.0],
        target: [0.0, 0.9, 0.0],
        fov_y_deg: 60.0,
    }
}

/// The picture row the ground under the origin is drawn on from [`side`]: a body's mask is
/// counted above it.
pub fn ground_row() -> usize {
    pixel(&side(), [0.0, 0.0, 0.0]).1.round() as usize
}

/// The pixel a world point lands on in a 320 x 240 picture of `camera`, (x, y) from the top
/// left.
pub fn pixel(camera: &Camera, p: [f64; 3]) -> (f64, f64) {
    let [x, y] = camera.project(p, 320.0 / 240.0).unwrap();
    ((x + 1.0) * 160.0, (1.0 - y) * 120.0)
}

/// A character with the body of `posture` handed over as its body ([`BodyMotion`]).
pub fn posed(upright: f64, reach_m: f64) -> BodyMotion {
    BodyMotion {
        upright: upright as f32,
        reach_m: reach_m as f32,
        ..BodyMotion::default()
    }
}

/// How far two palettes are apart: the largest difference of their columns.
pub fn palettes_apart(a: &[Mat4], b: &[Mat4]) -> f32 {
    a.iter()
        .zip(b)
        .flat_map(|(x, y)| std::iter::zip(x.to_cols_array(), y.to_cols_array()))
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f32::max)
}

/// The lowest vertex of the body under a palette, metres: over every prim, as the engine
/// skins it.
pub fn lowest_vertex(data: &ModelData, palette: &[Mat4]) -> f32 {
    let mut lowest = f32::INFINITY;
    for prim in &data.prims {
        for ((p, j), w) in prim
            .positions
            .iter()
            .zip(prim.joints.iter())
            .zip(prim.weights.iter())
        {
            let v = glam::Vec4::new(p[0], p[1], p[2], 1.0);
            let mut sum = glam::Vec4::ZERO;
            for k in 0..4 {
                let m = palette
                    .get(usize::from(j[k]))
                    .copied()
                    .unwrap_or(Mat4::IDENTITY);
                sum += m * v * w[k];
            }
            lowest = lowest.min(sum.y / sum.w);
        }
    }
    lowest
}

/// A 1280x720 still of a picture, written under `out/prone-clips-evidence/`.
pub fn evidence(name: &str, p: &Picture) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR")
        .map_or_else(
            || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out"),
            std::path::PathBuf::from,
        )
        .join("prone-clips-evidence");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(
        &path,
        gamecraft_render::encode_png(&p.rgba, p.width, p.height).unwrap(),
    )
    .unwrap();
    println!("wrote {}", path.display());
}
