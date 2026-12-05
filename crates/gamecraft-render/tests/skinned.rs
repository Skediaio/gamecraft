//! Skinned meshes drawn skinned (`docs/design/characters.md`, *What is not here yet*): a
//! model whose glTF mesh has a skin is uploaded with its joints and weights and drawn by a
//! skinned item, posed by a palette per instance; a skinned model without a pose draws in its
//! bind pose, exactly as its rigid twin. The numbers that prove it are CPU numbers (the parse)
//! and pictures compared by pixel counts: the mannequin is a human body, and no picture of
//! it is written or opened here. The GPU tests skip without an adapter (and fail with
//! `GAMECRAFT_REQUIRE_GPU=1`). The models are built in the test, except the mannequin
//! (`examples/characters/mannequin.glb`, `tools/characters/mannequin.py`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_project::model::split_glb;
use gamecraft_project::textures::pack_glb;
use gamecraft_render::locomotion::{Band, LocomotionState, Mode, State};
use gamecraft_render::model::{self, ModelData};
use gamecraft_render::pose::Pose;
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, headless_gpu};
use gamecraft_world::{Character, Component, EntityDraft, Model, ModelCollider, World};
use glam::Mat4;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

const BODY: &str = "characters/mannequin.glb";
/// What the mannequin's file says of itself at load: nothing, since it has every clip of the
/// locomotion graph (`idle`, `walk`, `run`, `crouch_idle`, `crouch_walk` since 2026-12-03,
/// `prone_idle` and `crawl` since 2026-12-04; until then it said two fallbacks, the prone
/// states falling back to the stance pose). `prefix` is what a sync puts before a model's
/// sentences.
fn prone_fallbacks(_prefix: &str) -> Vec<String> {
    Vec::new()
}

/// What a sync says of the mannequin: nothing.
fn body_problems() -> Vec<String> {
    prone_fallbacks(&format!("Model `{BODY}`: "))
}
const PLANK: &str = "models/plank.glb";
const RIGID: &str = "models/plank-rigid.glb";

const ARMATURE: usize = 0;
const JOINT_A: usize = 1;
const JOINT_B: usize = 2;
const PLANK_NODE: usize = 3;

const U16: u32 = 5123;
const F32: u32 = 5126;

/// The identity matrix, column-major.
fn identity() -> [f64; 16] {
    [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]
}

/// A translation, column-major.
fn moved(x: f64, y: f64, z: f64) -> [f64; 16] {
    let mut m = identity();
    m[12] = x;
    m[13] = y;
    m[14] = z;
    m
}

/// The corners of the plank, where the file has them.
const CORNERS: [[f32; 3]; 8] = [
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

fn matrices(ms: &[[f64; 16]]) -> Vec<u8> {
    f32s(&ms.iter().flatten().map(|&v| v as f32).collect::<Vec<_>>())
}

/// A plank from the origin to (2, 0.2, 0.1): eight corners shared by twelve triangles, bound to
/// two joints by linear weights (x = 0 hangs on joint A alone, x = 2 three quarters on joint
/// B). The inverse bind matrices are the inverses of the joints' rest transforms, as a usual
/// export gives them: the bind pose is the rest pose. One plain material.
fn plank(node: Value, ibm: &[[f64; 16]]) -> Vec<u8> {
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
fn skinned_plank() -> Vec<u8> {
    plank(
        json!({"name": "Plank", "mesh": 0, "skin": 0}),
        &[identity(), moved(0.0, -1.0, 0.0)],
    )
}

/// The rigid twin of [`skinned_plank`]: the same file with its skin taken out, so the plank is
/// a rigid primitive its node places (at the origin, where the bind pose has it).
fn rigid_plank() -> Vec<u8> {
    plank(json!({"name": "Plank", "mesh": 0}), &[])
}

/// Appends an accessor of `f32` values to a GLB's JSON and binary chunk (a new buffer view at
/// the end of the chunk), and gives its index.
fn accessor(doc: &mut Value, bin: &mut Vec<u8>, kind: &str, count: usize, values: &[f32]) -> usize {
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let view = doc["bufferViews"].as_array().map_or(0, |v| v.len());
    doc["bufferViews"].as_array_mut().unwrap().push(json!({
        "buffer": 0, "byteOffset": bin.len(), "byteLength": values.len() * 4
    }));
    bin.extend(values.iter().flat_map(|v| v.to_le_bytes()));
    let at = doc["accessors"].as_array().map_or(0, |a| a.len());
    let mut a = json!({"bufferView": view, "componentType": F32, "count": count, "type": kind});
    if kind == "VEC3" {
        let mut lo = [f32::MAX; 3];
        let mut hi = [f32::MIN; 3];
        for v in values.chunks(3).take(count) {
            for k in 0..3 {
                lo[k] = lo[k].min(v[k]);
                hi[k] = hi[k].max(v[k]);
            }
        }
        a["min"] = json!(lo);
        a["max"] = json!(hi);
    }
    doc["accessors"].as_array_mut().unwrap().push(a);
    at
}

/// Appends an accessor of unsigned shorts to a GLB's JSON and binary chunk, and gives its index.
fn accessor_u16(
    doc: &mut Value,
    bin: &mut Vec<u8>,
    kind: &str,
    count: usize,
    values: &[u16],
) -> usize {
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let view = doc["bufferViews"].as_array().map_or(0, |v| v.len());
    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    doc["bufferViews"].as_array_mut().unwrap().push(json!({
        "buffer": 0, "byteOffset": bin.len(), "byteLength": bytes.len()
    }));
    bin.extend(bytes);
    let at = doc["accessors"].as_array().map_or(0, |a| a.len());
    doc["accessors"].as_array_mut().unwrap().push(json!({
        "bufferView": view, "componentType": U16, "count": count, "type": kind
    }));
    at
}

/// A box from `lo` to `hi` (24 corners, 12 triangles), every vertex bound to `joint` alone
/// when given (`joint` is a palette row), rigid otherwise; `origin` is taken off the
/// positions (a rigid item's origin is its socket's point). Appends a mesh named `name` to
/// the document and gives the mesh's index.
fn box_mesh(
    doc: &mut Value,
    bin: &mut Vec<u8>,
    name: &str,
    (lo, hi, origin): ([f32; 3], [f32; 3], [f32; 3]),
    (joint, color): (Option<u16>, [f32; 3]),
) -> usize {
    let corners = |lo: [f32; 3], hi: [f32; 3]| -> Vec<[f32; 3]> {
        let mut v = Vec::new();
        for z in [lo[2], hi[2]] {
            for y in [lo[1], hi[1]] {
                for x in [lo[0], hi[0]] {
                    v.push([x - origin[0], y - origin[1], z - origin[2]]);
                }
            }
        }
        v
    };
    let c = corners(lo, hi);
    // Per face its four corners, wound counter-clockwise from outside.
    let faces: [([usize; 4], [f32; 3]); 6] = [
        ([0, 1, 3, 2], [0.0, 0.0, -1.0]),
        ([4, 6, 7, 5], [0.0, 0.0, 1.0]),
        ([0, 4, 5, 1], [-1.0, 0.0, 0.0]),
        ([2, 3, 7, 6], [1.0, 0.0, 0.0]),
        ([0, 2, 6, 4], [0.0, -1.0, 0.0]),
        ([1, 5, 7, 3], [0.0, 1.0, 0.0]),
    ];
    let (mut positions, mut normals, mut indices) = (Vec::new(), Vec::new(), Vec::<u16>::new());
    for (quad, n) in faces {
        let base = u16::try_from(positions.len() / 3).unwrap();
        for &k in &quad {
            positions.extend_from_slice(&c[k]);
            normals.extend_from_slice(&n);
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    let count = positions.len() / 3;
    let position = accessor(doc, bin, "VEC3", count, &positions);
    let normal = accessor(doc, bin, "VEC3", count, &normals);
    let index = accessor_u16(doc, bin, "SCALAR", indices.len(), &indices);
    let mut attributes = json!({"POSITION": position, "NORMAL": normal});
    if let Some(j) = joint {
        // JOINTS_0 as unsigned shorts, WEIGHTS_0 as floats, as the format asks.
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let view = doc["bufferViews"].as_array().map_or(0, |v| v.len());
        let shorts: Vec<u16> = (0..count).flat_map(|_| [j, 0, 0, 0]).collect();
        let bytes: Vec<u8> = shorts.iter().flat_map(|v| v.to_le_bytes()).collect();
        doc["bufferViews"].as_array_mut().unwrap().push(json!({
            "buffer": 0, "byteOffset": bin.len(), "byteLength": bytes.len()
        }));
        bin.extend(bytes);
        let at = doc["accessors"].as_array().map_or(0, |a| a.len());
        doc["accessors"].as_array_mut().unwrap().push(json!({
            "bufferView": view, "componentType": U16, "count": count, "type": "VEC4"
        }));
        attributes["JOINTS_0"] = json!(at);
        let weights: Vec<f32> = (0..count).flat_map(|_| [1.0, 0.0, 0.0, 0.0]).collect();
        attributes["WEIGHTS_0"] = json!(accessor(doc, bin, "VEC4", count, &weights));
    }
    let material = doc["materials"].as_array().map_or(0, |m| m.len());
    doc["materials"].as_array_mut().unwrap().push(json!({
        "name": name, "pbrMetallicRoughness": {"baseColorFactor": [color[0], color[1], color[2], 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.8}
    }));
    let at = doc["meshes"].as_array().map_or(0, |m| m.len());
    doc["meshes"].as_array_mut().unwrap().push(json!({
        "name": name, "primitives": [{"attributes": attributes, "indices": index, "material": material}]
    }));
    at
}

/// A garment skinned on the mannequin's skeleton: the body's joints, skin and sockets, with
/// one olive box of its own over the chest, bound to `spine_03` alone (the body's region
/// meshes are left out). It declares that it hides the wearer's torso.
fn vest() -> Vec<u8> {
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
fn coat() -> Vec<u8> {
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
fn helmet() -> Vec<u8> {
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
fn box_body() -> Vec<u8> {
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

fn animated_helmet() -> Vec<u8> {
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

#[test]
fn bone_mounted_slot_keeps_its_authored_animation_and_part_state() {
    use gamecraft_render::HeldPart;
    use gamecraft_render::held::{Hands, Switch};
    use gamecraft_world::{Launcher, WeaponSlot, Weapons};

    let Some((_gpu, mut r)) = gpu() else { return };
    let body = box_body();
    let weapon = animated_helmet();
    r.provide_asset(BODY, body.clone());
    r.provide_asset("models/animated.glb", weapon.clone());
    let (mut world, hf) = flat();
    world.set_model_sockets(measured(BODY, &body));
    let id = world
        .add_entity(EntityDraft {
            name: "Box".into(),
            components: vec![
                component(BODY),
                Component::Character(Character::default()),
                Component::Weapons(Weapons {
                    slots: vec![
                        WeaponSlot {
                            name: "one".into(),
                            launcher: Launcher::default(),
                            model: Some("models/animated.glb".into()),
                            held_socket: Some("head".into()),
                            stowed_socket: None,
                            attachments: Vec::new(),
                            switch_s: 1.0,
                        },
                        WeaponSlot {
                            name: "two".into(),
                            launcher: Launcher::default(),
                            model: None,
                            held_socket: None,
                            stowed_socket: None,
                            attachments: Vec::new(),
                            switch_s: 1.0,
                        },
                    ],
                    active: 0,
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let _ = r.sync(&world, Some(&hf));
    let rest = picture(&mut r, front(), 0.0);
    r.set_held_parts(BTreeMap::from([(
        id,
        vec![HeldPart {
            node: "helmet".into(),
            clip: Some("open".into()),
        }],
    )]));
    let state = picture(&mut r, front(), 0.0);
    let state_pixels = differing(&rest, &state);
    println!("bone slot held state: {state_pixels} changed pixels");
    assert!(state_pixels > 20);
    r.set_held_parts(BTreeMap::new());
    r.set_hands(BTreeMap::from([(
        id,
        Hands {
            active: 1,
            switching: Some(Switch {
                from: 0,
                to: 1,
                progress: 0.25,
            }),
        },
    )]));
    let animated = picture(&mut r, front(), 0.0);
    r.set_held_parts(BTreeMap::from([(
        id,
        vec![HeldPart {
            node: "helmet".into(),
            clip: Some("open".into()),
        }],
    )]));
    let both = picture(&mut r, front(), 0.0);
    assert_eq!(differing(&animated, &both), 0);
    r.set_held_parts(BTreeMap::new());
    let (text, bin) = split_glb(&weapon).unwrap();
    let mut doc: Value = serde_json::from_slice(text).unwrap();
    doc["animations"].as_array_mut().unwrap().remove(0);
    r.provide_asset(
        "models/animated.glb",
        pack_glb(&serde_json::to_vec(&doc).unwrap(), bin).unwrap(),
    );
    let _ = r.sync(&world, Some(&hf));
    let no_clip = picture(&mut r, front(), 0.0);
    let clip_pixels = differing(&no_clip, &animated);
    println!("bone slot switch: {clip_pixels} changed pixels");
    assert!(clip_pixels > 20);
}

/// The same GLB with its animations taken out: skinned, with nothing to pose it.
fn without_animations(glb: &[u8]) -> Vec<u8> {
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
fn rigid_twin(glb: &[u8]) -> Vec<u8> {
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

fn body() -> Vec<u8> {
    let path = repo().join("examples/characters/mannequin.glb");
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn parse(bytes: &[u8]) -> ModelData {
    model::parse(bytes, &|_: &str| None).expect("the model reads")
}

// ------------------------------------------------------------------------- on the CPU

/// A primitive of a node with a skin keeps the positions and the normals of the file (the
/// transform of its node is not applied), carries its joints and weights, is a list of its own
/// per skin, and moves with no animated node. The skin is read with its joints, their names and
/// their inverse bind matrices; the usual export binds in the rest pose.
#[test]
fn a_skinned_primitive_keeps_its_positions_and_carries_its_skin() {
    let data = parse(&skinned_plank());
    assert_eq!(data.skins.len(), 1, "one skin");
    let skin = &data.skins[0];
    assert_eq!(skin.name.as_deref(), Some("PlankSkin"));
    assert_eq!(skin.joints, vec![JOINT_A, JOINT_B]);
    assert_eq!(skin.names, ["joint_a", "joint_b"]);
    assert!(skin.bind_is_rest, "the bind pose is the rest pose");
    let ibm: Vec<f64> = skin.inverse_bind[1]
        .to_cols_array()
        .iter()
        .map(|&x| x as f64)
        .collect();
    assert!(
        ibm.iter()
            .zip(moved(0.0, -1.0, 0.0))
            .all(|(a, b)| (a - b).abs() < 1e-6),
        "{ibm:?}"
    );
    assert_eq!(data.prims.len(), 1, "one prim: {:?}", data.prims);
    let prim = &data.prims[0];
    assert_eq!(prim.skin, Some(0));
    assert_eq!(prim.mover, None, "never an animated node's");
    assert_eq!(prim.positions.len(), 8);
    for (p, c) in prim.positions.iter().zip(CORNERS) {
        assert_eq!(*p, c, "where the file has it");
    }
    assert_eq!(prim.normals.len(), 8, "made when the file has none");
    assert_eq!(prim.joints[0], [0, 0, 0, 0]);
    assert!((prim.weights[0][0] - 1.0).abs() < 1e-6);
    assert_eq!(prim.joints[1], [1, 0, 0, 0], "heaviest first");
    assert!((prim.weights[1][0] - 0.75).abs() < 1e-6);
    assert!((prim.weights[1][1] - 0.25).abs() < 1e-6);
    assert_eq!(prim.indices.len(), 36);
    assert_eq!(data.triangles(), 12);
    assert!(data.warnings.is_empty(), "{:?}", data.warnings);
    // The size is measured in the bind pose, where the file has the vertices: the box's
    // diagonal, 2 m by 0.2 m by 0.1 m.
    assert!(
        (data.lods.size_m - 2.0125).abs() < 0.01,
        "{}",
        data.lods.size_m
    );
}

/// The transform of a skinned mesh's node is not applied (the glTF skinning rule): a plank
/// whose node is moved and turned reads where the file has it, where its rigid twin reads
/// moved and turned.
#[test]
fn the_transform_of_a_skinned_node_is_not_applied() {
    let turned = plank(
        json!({"name": "Plank", "mesh": 0, "skin": 0, "translation": [5.0, 0.0, 0.0]}),
        &[identity(), moved(0.0, -1.0, 0.0)],
    );
    let data = parse(&turned);
    assert_eq!(data.prims[0].skin, Some(0));
    assert_eq!(
        data.prims[0].positions[1],
        [2.0, 0.0, 0.0],
        "not moved by its node"
    );
    let rigid = parse(&rigid_twin(&turned));
    assert!(rigid.skins.is_empty());
    assert_eq!(rigid.prims[0].skin, None);
    assert_eq!(
        rigid.prims[0].positions[1],
        [7.0, 0.0, 0.0],
        "moved by its node"
    );
}

/// A rigid model is as before: no skin, no joints, its primitive's `skin` is `None`.
#[test]
fn a_model_without_skins_reads_as_before() {
    let data = parse(&rigid_plank());
    assert!(data.skins.is_empty());
    assert_eq!(data.prims.len(), 1);
    assert_eq!(data.prims[0].skin, None);
    assert!(data.prims[0].joints.is_empty());
    assert!(data.prims[0].weights.is_empty());
    assert_eq!(data.prims[0].positions[1], [2.0, 0.0, 0.0]);
}

/// A skin of more joints than a palette holds is refused by the reader: its primitives are
/// rigid ones, as before, and the sentence is in the warnings; nothing of it reaches the GPU.
#[test]
fn a_refused_skin_is_drawn_rigid_and_said() {
    let mut bytes = skinned_plank();
    let (text, bin) = split_glb(&bytes).unwrap();
    let bin = bin.unwrap();
    let mut doc: Value = serde_json::from_slice(text).unwrap();
    // 257 joints: nodes `joint_k` under the armature, all but the first two without a mesh.
    let mut joints = vec![JOINT_A, JOINT_B];
    let mut children = doc["nodes"][ARMATURE]["children"]
        .as_array()
        .unwrap()
        .clone();
    {
        let nodes = doc["nodes"].as_array_mut().unwrap();
        for k in 0..257 {
            let at = nodes.len();
            nodes.push(json!({"name": format!("joint_{k}")}));
            children.push(json!(at));
            joints.push(at);
        }
    }
    doc["nodes"][ARMATURE]["children"] = json!(children);
    doc["skins"][0]["joints"] = json!(joints);
    let ibm = vec![identity(); joints.len()];
    // The inverse bind matrices accessor again, with a matrix per joint.
    let mut bigger = bin.to_vec();
    bigger.extend_from_slice(&matrices(&ibm));
    let view = doc["bufferViews"].as_array().unwrap().len();
    doc["bufferViews"].as_array_mut().unwrap().push(json!({
        "buffer": 0, "byteOffset": bin.len(), "byteLength": ibm.len() * 64
    }));
    let accessor = doc["accessors"].as_array().unwrap().len();
    doc["accessors"].as_array_mut().unwrap().push(json!({
        "bufferView": view,
        "componentType": F32,
        "count": ibm.len(),
        "type": "MAT4",
    }));
    doc["skins"][0]["inverseBindMatrices"] = json!(accessor);
    bytes = pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bigger)).unwrap();
    let data = parse(&bytes);
    assert!(data.skins.is_empty(), "refused: {:?}", data.skins);
    assert_eq!(data.prims.len(), 1);
    assert_eq!(data.prims[0].skin, None, "rigid");
    assert!(data.prims[0].joints.is_empty());
    assert_eq!(data.prims[0].positions[1], [2.0, 0.0, 0.0]);
    let said: Vec<&String> = data
        .warnings
        .iter()
        .filter(|w| w.contains("refused") && w.contains("256"))
        .collect();
    assert_eq!(said.len(), 1, "{:?}", data.warnings);
}

/// Two skins make two lists under one material: each is drawn with its own palette.
#[test]
fn two_skins_are_two_prims_under_one_material() {
    let a = plank(
        json!({"name": "Plank", "mesh": 0, "skin": 0}),
        &[identity(), identity()],
    );
    let (text, bin) = split_glb(&a).unwrap();
    let bin = bin.unwrap();
    let mut doc: Value = serde_json::from_slice(text).unwrap();
    // A second skin over the same two joints, and a second node showing the same mesh with it,
    // moved a metre up (a rigid node would be: the skinning rule ignores it).
    let second = doc["nodes"].as_array().unwrap().len();
    doc["nodes"].as_array_mut().unwrap().push(json!({
        "name": "Plank2", "mesh": 0, "skin": 1, "translation": [0.0, 1.0, 0.0]
    }));
    let mut children = doc["nodes"][ARMATURE]["children"]
        .as_array()
        .unwrap()
        .clone();
    children.push(json!(second));
    doc["nodes"][ARMATURE]["children"] = json!(children);
    let mut skins = doc["skins"].as_array().unwrap().clone();
    skins[0]["name"] = json!("PlankSkin");
    let mut again = skins[0].clone();
    again["name"] = json!("PlankSkin2");
    skins.push(again);
    doc["skins"] = json!(skins);
    let data = parse(&pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(bin)).unwrap());
    assert_eq!(data.skins.len(), 2);
    assert_eq!(data.skins[1].name.as_deref(), Some("PlankSkin2"));
    let mut skins: Vec<Option<usize>> = data.prims.iter().map(|p| p.skin).collect();
    skins.sort();
    assert_eq!(skins, [Some(0), Some(1)], "two lists under one material");
    assert_eq!(data.prims[0].positions, data.prims[1].positions);
}

/// The mannequin is read skinned: one skin of the 74 canonical joints with their names, every
/// vertex bound to four joints of it, the bind pose the rest pose, and one list for the sixteen
/// body regions (they share one material and one skin).
#[test]
fn the_mannequin_is_read_skinned() {
    let data = parse(&body());
    assert_eq!(data.skins.len(), 1);
    let skin = &data.skins[0];
    assert_eq!(skin.joints.len(), 74);
    assert_eq!(skin.names.len(), 74);
    assert_eq!(skin.names.first().map(String::as_str), Some("root"));
    assert_eq!(skin.names.get(73).map(String::as_str), Some("ball_r"));
    assert!(skin.names.iter().any(|n| n == "pelvis"));
    assert!(skin.bind_is_rest);
    assert!(skin.inverse_bind.iter().all(|m| m.is_finite()));
    assert_eq!(
        data.prims.len(),
        1,
        "the regions share one material and one skin"
    );
    let prim = &data.prims[0];
    assert_eq!(prim.skin, Some(0));
    assert_eq!(prim.joints.len(), prim.positions.len());
    assert_eq!(prim.weights.len(), prim.positions.len());
    assert!(prim.joints.iter().flatten().all(|&j| usize::from(j) < 74));
    let min_y = prim
        .positions
        .iter()
        .map(|p| p[1])
        .fold(f32::INFINITY, f32::min);
    let max_y = prim
        .positions
        .iter()
        .map(|p| p[1])
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(min_y.abs() < 1e-3, "the soles on the ground: {min_y}");
    assert!((max_y - 1.80).abs() < 0.01, "1.80 m tall: {max_y}");
    println!(
        "mannequin: {} joints, {} vertices, {} triangles, {} prims",
        skin.joints.len(),
        prim.positions.len(),
        prim.indices.len() / 3,
        data.prims.len()
    );
}

/// The mannequin is a character's rig: the stance roles are found by the canonical names, the
/// head's centre and radius come from the rest pose and the box, the four stance clips are
/// there, and the palette of the bind pose (the rest pose under identity) is the identity.
#[test]
fn the_mannequin_is_posed_on_the_canonical_skeleton() {
    let data = parse(&body());
    assert_eq!(data.warnings, prone_fallbacks(""), "{:?}", data.warnings);
    let rig = data.rig.as_ref().expect("the body has a rig");
    let skeleton = &rig.skeleton;
    assert_eq!(skeleton.len(), 74, "one palette slot a joint");
    for (role, name) in [
        (skeleton.roles.hips, "pelvis"),
        (skeleton.roles.chest, "neck_01"),
        (skeleton.roles.head, "head"),
        (skeleton.roles.eye, "eyes"),
    ] {
        assert_eq!(role, skeleton.joint(name), "the role of `{name}`");
    }
    assert_eq!(skeleton.roles.legs.len(), 2);
    assert_eq!(Some(skeleton.roles.legs[0].hip), skeleton.joint("thigh_l"));
    assert_eq!(Some(skeleton.roles.legs[1].foot), skeleton.joint("foot_r"));
    assert!((f64::from(skeleton.stand_height()) - 1.80).abs() < 0.01);
    assert!((0.09..0.14).contains(&skeleton.head_radius));
    assert_eq!(rig.stance.keys().len(), 4, "four stance clips");
    assert!(rig.stance.missing().is_empty());
    assert_eq!(data.warnings, prone_fallbacks(""), "{:?}", data.warnings);
    // The bind pose: the rest pose's globals against the inverse bind matrices.
    let bind = skeleton.palette(&skeleton.rig.rest_space());
    assert_eq!(bind.len(), 74);
    for (j, m) in bind.iter().enumerate() {
        let off = (*m - Mat4::IDENTITY).to_cols_array();
        assert!(
            off.iter().all(|d| d.abs() < 1e-5),
            "joint {j} (`{}`) is not the identity in the bind pose: {off:?}",
            skeleton.joints[j].name
        );
    }
    println!(
        "rig: {} joints, palette {} bytes, stand height {:.3} m",
        skeleton.len(),
        skeleton.palette_bytes(),
        skeleton.stand_height()
    );
}

/// A model whose skin is not the canonical skeleton's has no rig: the plank (skinned, with no
/// clips) keeps why in `rig_missing` and nothing is said of a static model that shows it.
#[test]
fn a_skinned_model_that_is_no_humanoid_has_no_rig() {
    let data = parse(&skinned_plank());
    assert!(data.rig.is_none());
    let why = data.rig_missing.as_deref().expect("said why");
    assert!(
        why.contains("no animation") || why.contains("canonical humanoid"),
        "{why}"
    );
    assert!(data.warnings.is_empty(), "{:?}", data.warnings);
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    r.provide_asset(PLANK, skinned_plank());
    let (mut world, hf) = flat();
    add(&mut world, "Plank", PLANK, false, [0.0; 3]);
    assert_eq!(
        r.sync(&world, Some(&hf)),
        Vec::<String>::new(),
        "a static plank needs no pose"
    );
}

// ------------------------------------------------------------------------ on a GPU

static SERIAL: Mutex<()> = Mutex::new(());

fn gpu() -> Option<(MutexGuard<'static, ()>, WorldRenderer)> {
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

fn flat() -> (World, gamecraft_world::HeightField) {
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

fn component(asset: &str) -> Component {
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
fn add(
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

fn picture(r: &mut WorldRenderer, camera: Camera, time_s: f64) -> Picture {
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
fn differing(a: &Picture, b: &Picture) -> usize {
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 2))
        .count()
}

/// A view of what stands at the origin, from its front right (the model faces -Z).
fn front() -> Camera {
    Camera {
        position: [-1.6, 1.3, -2.4],
        target: [0.0, 0.9, 0.0],
        fov_y_deg: 60.0,
    }
}

/// A view of the plank at the origin, from above its front.
fn above() -> Camera {
    Camera {
        position: [1.0, 2.5, -2.5],
        target: [1.0, 0.0, 0.0],
        fov_y_deg: 60.0,
    }
}

/// The skinned plank draws as its rigid twin in the bind pose: two worlds, each with the plank
/// as a static model at the origin, give the same picture to within a handful of edge pixels. A
/// static model's skinned mesh is a part of its plain item, as a rigid one's is.
#[test]
fn a_skinned_plank_draws_as_its_rigid_twin() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    r.provide_asset(PLANK, skinned_plank());
    r.provide_asset(RIGID, rigid_plank());
    let (mut a, hf) = flat();
    add(&mut a, "Plank", PLANK, false, [0.0; 3]);
    let (mut b, _) = flat();
    add(&mut b, "Plank", RIGID, false, [0.0; 3]);
    assert_eq!(r.sync(&a, Some(&hf)), Vec::<String>::new());
    let skinned = picture(&mut r, above(), 0.0);
    let items = r.item_count();
    assert_eq!(
        r.skinned_items(),
        0,
        "a static model's skinned mesh is drawn in its bind pose by its plain item, with its \
         levels and its draw distance"
    );
    assert_eq!(r.sync(&b, Some(&hf)), Vec::<String>::new());
    let rigid = picture(&mut r, above(), 0.0);
    assert_eq!(r.item_count(), items, "the same number of items");
    assert_eq!(r.skinned_items(), 0, "the rigid twin's item is a plain one");
    let (bare, _) = flat();
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    let empty = picture(&mut r, above(), 0.0);
    let covered = differing(&skinned, &empty);
    let differs = differing(&skinned, &rigid);
    println!("plank: {covered} pixels covered, {differs} differ from the rigid twin");
    assert!(covered > 300, "the plank is in the picture: {covered}");
    assert!(
        differs <= covered / 100,
        "{covered} covered, {differs} differ from the rigid twin"
    );
}

/// A skinned model without a rig draws in its bind pose, exactly as its rigid twin: the
/// mannequin with its clips taken out (skinned, nothing to pose it with) against its rigid
/// twin, by pixel count (it is a human body: no picture of it is written or opened). With its
/// clips, the body is posed (it stands at ease, the arms hanging) and differs from the twin.
#[test]
fn the_mannequin_draws_as_its_rigid_twin_in_its_bind_pose() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    let bytes = body();
    r.provide_asset(BODY, bytes.clone());
    let still = "characters/mannequin-unposed.glb";
    r.provide_asset(still, without_animations(&bytes));
    let rigid = "characters/mannequin-rigid.glb";
    r.provide_asset(rigid, rigid_twin(&bytes));
    let (mut a, hf) = flat();
    add(&mut a, "Body", still, true, [0.0; 3]);
    let (mut b, _) = flat();
    add(&mut b, "Body", rigid, true, [0.0; 3]);
    let (mut c, _) = flat();
    add(&mut c, "Body", BODY, true, [0.0; 3]);
    assert_eq!(
        r.sync(&a, Some(&hf)),
        vec![format!(
            "Model `{still}`: a character wears it, but it is not posed: the file has no \
             animation, so no stance clips; it is drawn in its bind pose, whatever the \
             simulation has its body do"
        )]
    );
    let unposed = picture(&mut r, front(), 0.0);
    let items = r.item_count();
    assert_eq!(r.skinned_items(), 1, "the body's one item is skinned");
    assert_eq!(r.sync(&b, Some(&hf)), Vec::<String>::new());
    let twin = picture(&mut r, front(), 0.0);
    assert_eq!(r.item_count(), items);
    assert_eq!(r.skinned_items(), 0);
    assert_eq!(r.sync(&c, Some(&hf)), body_problems());
    let posed = picture(&mut r, front(), 0.0);
    assert_eq!(r.skinned_items(), 1);
    let (bare, _) = flat();
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    let empty = picture(&mut r, front(), 0.0);
    let covered = differing(&unposed, &empty);
    let differs = differing(&unposed, &twin);
    let moved = differing(&posed, &twin);
    println!(
        "mannequin: {covered} pixels covered, {differs} differ from the rigid twin in the bind \
         pose, {moved} once it stands at ease"
    );
    assert!(covered > 1500, "the body is in the picture: {covered}");
    assert!(
        differs <= covered / 25,
        "{covered} covered, {differs} differ from the rigid twin in the bind pose"
    );
    assert!(moved > covered / 4, "posed, the arms hang: {moved}");
}

/// A character with a skinned model walks without a rebuild: its skinned item follows, the
/// picture shows the body where it went, and no palette problem is said.
#[test]
fn a_skinned_character_walks_without_a_rebuild() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    r.provide_asset(BODY, body());
    let (mut world, hf) = flat();
    let walker = add(&mut world, "Walker", BODY, true, [0.0; 3]);
    assert_eq!(r.sync(&world, Some(&hf)), body_problems());
    let ground = r.item_count();
    let rebuilds = r.rebuild_count();
    let at = |x: f64| Camera {
        position: [x - 1.6, 1.3, -2.4],
        target: [x, 0.9, 0.0],
        fov_y_deg: 60.0,
    };
    for step in 1..=10 {
        let e = world.entity_mut(walker).unwrap();
        e.position = [f64::from(step), 0.0, 0.0];
        e.rotation_y_deg = 25.0;
        assert_eq!(r.sync(&world, Some(&hf)), body_problems());
    }
    assert_eq!(r.rebuild_count(), rebuilds, "walking is no rebuild");
    assert_eq!(r.item_count(), ground, "the same items");
    assert_eq!(r.skinned_items(), 1);
    let there = picture(&mut r, at(10.0), 0.0);
    let away = picture(&mut r, at(0.0), 0.0);
    let moved = differing(&there, &away);
    assert!(
        moved > 2000,
        "the body is where the character went: {moved} pixels differ between the two places"
    );
    let stats = r.count_models(&at(10.0), 4.0 / 3.0);
    let body = stats
        .iter()
        .find(|m| m.asset == BODY)
        .expect("the body's row");
    assert_eq!(body.instances, 1);
    assert_eq!(body.drawn, 1);
}

/// The sockets the host measures in a model, by the asset's path.
fn measured(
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
struct Mask {
    pixels: usize,
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
}

impl Mask {
    /// The mask of `p` over `empty`, counting the rows above `above` only: the ground under a
    /// body is shaded by it (the sky's soft shadow, contact shadows), and is no body.
    fn of(p: &Picture, empty: &Picture, above: usize) -> Option<Mask> {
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

    fn width(&self) -> usize {
        self.x1 - self.x0 + 1
    }

    fn height(&self) -> usize {
        self.y1 - self.y0 + 1
    }

    /// How wide the body is in `p` over the rows `rows` (counted against `empty`): the torso
    /// and the head of a standing body, where no ground behind it is in the picture.
    fn width_over(p: &Picture, empty: &Picture, rows: std::ops::Range<usize>) -> usize {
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
fn side() -> Camera {
    Camera {
        position: [-3.4, 0.9, 0.0],
        target: [0.0, 0.9, 0.0],
        fov_y_deg: 60.0,
    }
}

/// The picture row the ground under the origin is drawn on from [`side`]: a body's mask is
/// counted above it.
fn ground_row() -> usize {
    pixel(&side(), [0.0, 0.0, 0.0]).1.round() as usize
}

/// The pixel a world point lands on in a 320 x 240 picture of `camera`, (x, y) from the top
/// left.
fn pixel(camera: &Camera, p: [f64; 3]) -> (f64, f64) {
    let [x, y] = camera.project(p, 320.0 / 240.0).unwrap();
    ((x + 1.0) * 160.0, (1.0 - y) * 120.0)
}

/// A character with the body of `posture` handed over as its body ([`BodyMotion`]).
fn posed(upright: f64, reach_m: f64) -> BodyMotion {
    BodyMotion {
        upright: upright as f32,
        reach_m: reach_m as f32,
        ..BodyMotion::default()
    }
}

/// A character in the mannequin is posed from what the host hands over: nothing handed over,
/// it stands at ease (`idle`) with the palette the CPU maths gives, to the bit; told its body
/// crouches, it is drawn lower after the crossfade; told it lies, it is drawn long and flat.
/// The top of what is drawn is where the maths puts the top of the head.
#[test]
fn a_character_is_drawn_in_the_stance_of_its_body() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    let bytes = body();
    r.provide_asset(BODY, bytes.clone());
    let data = parse(&bytes);
    let rig = data.rig.as_ref().expect("the body has a rig");
    let set = rig
        .locomotion
        .as_ref()
        .expect("the body has locomotion clips");
    let (mut world, hf) = flat();
    let id = add(&mut world, "Body", BODY, true, [0.0; 3]);
    let (bare, _) = flat();
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    let empty = picture(&mut r, side(), 0.0);
    assert_eq!(r.sync(&world, Some(&hf)), body_problems());
    // What the renderer hands VisionCraft is what the maths gives: a fresh state's first step
    // enters the idle without a fade, at its first key.
    let standing = picture(&mut r, side(), 0.0);
    let palette = r.character_palette(id).expect("the body is posed").to_vec();
    assert_eq!(palette.len(), 74, "a palette the size of the skin");
    assert!(palette.iter().all(|m| m.is_finite()));
    let mut expected = LocomotionState::default();
    let mut shown = expected.step(
        set,
        &rig.skeleton,
        &BodyMotion::default().motion(&Character::default(), 0.0),
        0.0,
    );
    assert_eq!(palette, shown.drawn.palette(&rig.skeleton));
    let stand = Mask::of(&standing, &empty, ground_row() - 6).expect("the body is in the picture");
    println!(
        "standing: {stand:?} ({} x {})",
        stand.width(),
        stand.height()
    );
    assert!(stand.pixels > 1000, "{stand:?}");
    // The ground behind the body, shaded by it, is in the picture below the hips: the width
    // is taken over the head and the torso.
    let torso = Mask::width_over(&standing, &empty, stand.y0..stand.y0 + 50);
    println!("standing: torso {} px wide, {} tall", torso, stand.height());
    assert!(
        stand.height() > 3 * torso,
        "standing is tall and thin from the side: {torso} x {}",
        stand.height()
    );
    // The top of the head as the maths has it, over the feet at the origin, lands on the top
    // row of the body in the picture.
    let top = shown
        .drawn
        .head_top(&rig.skeleton)
        .expect("the head's top")
        .to_array();
    let (_, y) = pixel(&side(), [top[0] as f64, top[1] as f64, top[2] as f64]);
    println!("head top at {top:?}, row {y}, drawn from row {}", stand.y0);
    assert!(
        (y - stand.y0 as f64).abs() <= 4.0,
        "the top of the head is drawn at row {}, the maths puts it at {y}",
        stand.y0
    );

    // Crouched: the middle crouch of the ladder. Three pictures 0.1 s apart carry the
    // crossfade to its end; the same steps on a fresh state give the expected palette.
    let crouching = posed(0.55, 0.0);
    r.set_bodies(BTreeMap::from([(id, crouching)]));
    let mut expected = LocomotionState::default();
    let mut crouched = None;
    for k in 1..=4 {
        crouched = Some(picture(&mut r, side(), 0.1 * f64::from(k)));
        shown = expected.step(
            set,
            &rig.skeleton,
            &crouching.motion(&Character::default(), 0.0),
            0.1,
        );
    }
    let crouched = crouched.expect("four pictures");
    let palette = r.character_palette(id).expect("posed").to_vec();
    assert_eq!(
        palette,
        shown.drawn.palette(&rig.skeleton),
        "crouched, to the bit"
    );
    let crouch = Mask::of(&crouched, &empty, ground_row() - 6).expect("drawn");
    println!(
        "crouched: {crouch:?} ({} x {})",
        crouch.width(),
        crouch.height()
    );
    assert!(
        crouch.height() * 10 < stand.height() * 7,
        "crouched is lower: {} against {}",
        crouch.height(),
        stand.height()
    );
    // (From the side a crouch is as deep as it is tall: the knees forward, the torso over
    // them; only its height tells it from standing here.)
    let top = f64::from(
        shown
            .drawn
            .head_top(&rig.skeleton)
            .expect("the head's top")
            .y,
    );
    assert!(
        (top - 0.55 * 1.8).abs() < 0.04,
        "the head at 0.55 of 1.8 m: {top}"
    );

    // Prone, up on the elbows: no prone clips, so the stance pose plays, still; the body lies
    // along the facing, long and flat from the side.
    let lying = posed(0.2, 1.2);
    r.set_bodies(BTreeMap::from([(id, lying)]));
    let mut expected = LocomotionState::default();
    let mut drawn = None;
    for k in 1..=4 {
        drawn = Some(picture(&mut r, side(), 0.4 + 0.1 * f64::from(k)));
        shown = expected.step(
            set,
            &rig.skeleton,
            &lying.motion(&Character::default(), 0.0),
            0.1,
        );
    }
    let prone = Mask::of(&drawn.expect("four pictures"), &empty, ground_row() - 6).expect("drawn");
    assert_eq!(
        r.character_palette(id).expect("posed"),
        shown.drawn.palette(&rig.skeleton)
    );
    println!("prone: {prone:?} ({} x {})", prone.width(), prone.height());
    assert!(
        prone.height() * 10 < stand.height() * 4,
        "prone is flat: {} against {}",
        prone.height(),
        stand.height()
    );
    assert!(
        prone.width() > 2 * prone.height(),
        "prone is long and flat from the side: {} x {}",
        prone.width(),
        prone.height()
    );
    // Handed nothing again, it stands at ease again (the breath goes on: a few pixels).
    r.set_bodies(BTreeMap::new());
    for k in 1..=3 {
        drop(picture(&mut r, side(), 0.8 + 0.1 * f64::from(k)));
    }
    let again = picture(&mut r, side(), 1.2);
    // (The breath and the sway of the idle go on: the odd edge pixel differs, the stance is
    // the same.)
    let risen = Mask::of(&again, &empty, ground_row() - 6).expect("drawn");
    assert!(
        (risen.y0 as i64 - stand.y0 as i64).abs() <= 5
            && (risen.height() as i64 - stand.height() as i64).abs() <= 5,
        "standing again: {risen:?} against {stand:?}"
    );
}

/// The mannequin's locomotion clips are found by name with their declared speeds, and nothing
/// falls back in the bands they cover.
#[test]
fn the_mannequin_has_its_locomotion_clips() {
    let data = parse(&body());
    let rig = data.rig.as_ref().expect("the body has a rig");
    let set = rig
        .locomotion
        .as_ref()
        .expect("the body has locomotion clips");
    for (band, mode, name) in [
        (Band::Stand, Mode::Idle, "idle"),
        (Band::Stand, Mode::Move, "walk"),
        (Band::Stand, Mode::Run, "run"),
        (Band::Crouch, Mode::Idle, "crouch_idle"),
        (Band::Crouch, Mode::Move, "crouch_walk"),
    ] {
        assert_eq!(
            set.plays(State::new(band, mode)),
            Some(name),
            "{}",
            State::new(band, mode).name()
        );
    }
    for (name, speed) in [("walk", 1.6), ("run", 5.0), ("crouch_walk", 0.96)] {
        let info = set.info(name).expect("declared");
        assert!(
            (info.speed_mps.unwrap_or(0.0) - speed).abs() < 1e-3,
            "{name}: {info:?}"
        );
        assert_eq!(info.looped, Some(true), "{name} loops");
    }
    assert_eq!(set.info("idle").and_then(|i| i.looped), Some(true));
    // The prone states fall back to the stance pose: said, and nothing else is.
    let said: Vec<&String> = set
        .sentences()
        .iter()
        .filter(|s| !s.contains("prone"))
        .collect();
    assert!(said.is_empty(), "{:?}", set.sentences());
    println!("locomotion sentences: {:?}", set.sentences());
}

/// How far two palettes are apart: the largest difference of their columns.
fn palettes_apart(a: &[Mat4], b: &[Mat4]) -> f32 {
    a.iter()
        .zip(b)
        .flat_map(|(x, y)| std::iter::zip(x.to_cols_array(), y.to_cols_array()))
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f32::max)
}

/// The lowest vertex of the body under a palette, metres: over every prim, as the engine
/// skins it.
fn lowest_vertex(data: &ModelData, palette: &[Mat4]) -> f32 {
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
fn evidence(name: &str, p: &Picture) {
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

/// A prone body plays the mannequin's own clips, and nothing is said of the file: still,
/// `prone_idle` (a breath: over half its cycle the palette changes by a few centimetres at
/// the most, never a crawl's reach, and the body stays on the ground); moving, `crawl` (half
/// a cycle on, the palette has changed by more than the breath, and the body stays on the
/// ground all through). The stills are the evidence.
#[test]
fn a_prone_body_plays_its_idle_and_crawls() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    let bytes = body();
    r.provide_asset(BODY, bytes.clone());
    let data = parse(&bytes);
    let rig = data.rig.as_ref().expect("the body has a rig");
    let set = rig
        .locomotion
        .as_ref()
        .expect("the body has locomotion clips");
    let clip = |name: &str| {
        set.clips()
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("the mannequin has `{name}`"))
    };
    let idle = clip("prone_idle");
    let crawl = clip("crawl");
    assert!(
        (f64::from(idle.duration) - 4.0).abs() < 1e-3,
        "{}",
        idle.duration
    );
    assert!(
        (f64::from(crawl.duration) - 2.0).abs() < 1e-3,
        "{}",
        crawl.duration
    );
    let (mut world, hf) = flat();
    let id = add(&mut world, "Lier", BODY, true, [0.0; 3]);
    let (bare, _) = flat();
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    let _ = picture(&mut r, side(), 0.0);
    // Nothing is said: the file has its prone clips (it said two fallbacks before
    // 2026-12-04).
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    let mut t = 0.0;
    let step = |r: &mut WorldRenderer, t: &mut f64, seconds: usize| {
        for _ in 0..seconds {
            *t += 1.0 / 60.0;
            let _ = picture(r, side(), *t);
        }
    };
    let at = |r: &mut WorldRenderer, t: f64| {
        let _ = picture(r, side(), t);
        r.character_palette(id).expect("posed").to_vec()
    };
    // The stills are drawn at the clock's own moment: a picture at the same time moves nothing.
    let still_of = |r: &mut WorldRenderer, name: &str, t: f64| {
        let p = r
            .render(&PictureRequest {
                width: 1280,
                height: 720,
                camera: side(),
                time_s: t,
                shadow_filter: None,
                exposure: None,
            })
            .unwrap();
        evidence(name, &p);
    };
    // Prone, still: the clips fade in over 0.2 s, then the idle breathes: half its 4 s cycle
    // on, the palette has moved by millimetres, not by a gait's swing.
    r.set_bodies(BTreeMap::from([(
        id,
        BodyMotion {
            upright: 0.2,
            ..BodyMotion::default()
        },
    )]));
    step(&mut r, &mut t, 30);
    let first = at(&mut r, t);
    still_of(&mut r, "prone-idle-0.png", t);
    step(&mut r, &mut t, 120);
    let still = at(&mut r, t);
    still_of(&mut r, "prone-idle-2.png", t);
    let breath = palettes_apart(&first, &still);
    println!("prone idle, half a breath apart: {breath:+.4}");
    assert!(breath > 1e-4, "the idle is still: nothing breathes");
    assert!(breath < 0.08, "the idle moves like a gait: {breath}");
    assert!(lowest_vertex(&data, &still) > -0.01, "under the ground");
    // Prone, crawling ahead at the clip's speed.
    let forward = gamecraft_math::yaw_forward(0.0);
    let crawl_speed = f64::from(
        set.info("crawl")
            .and_then(|info| info.speed_mps)
            .unwrap_or(0.32),
    );
    assert!((crawl_speed - 0.32).abs() < 1e-6, "{crawl_speed}");
    r.set_bodies(BTreeMap::from([(
        id,
        BodyMotion {
            upright: 0.2,
            velocity: [forward.x * crawl_speed, 0.0, forward.z * crawl_speed],
            ..BodyMotion::default()
        },
    )]));
    step(&mut r, &mut t, 30);
    let a = at(&mut r, t);
    still_of(&mut r, "crawl-0.png", t);
    let mut lowest_all = lowest_vertex(&data, &a);
    // A cycle is 2 s: every quarter of it the body is on the ground.
    for quarter in 1..=4 {
        step(&mut r, &mut t, 30);
        let low = lowest_vertex(&data, r.character_palette(id).expect("posed"));
        lowest_all = lowest_all.min(low);
        if quarter == 2 {
            still_of(&mut r, "crawl-1.png", t);
        }
    }
    let b = at(&mut r, t);
    let swung = palettes_apart(&a, &b);
    println!("crawl, a cycle apart: {swung:+.4}; lowest vertex {lowest_all:+.4}");
    // A cycle later the crawl is where it was (it loops); half a cycle it is not.
    step(&mut r, &mut t, 60);
    let half = at(&mut r, t);
    let reached = palettes_apart(&b, &half);
    println!("crawl, half a cycle on: {reached:+.4}");
    assert!(
        reached > 0.08,
        "the crawl moves the body less than a breath: {reached}"
    );
    assert!(swung < 0.02, "a cycle on the crawl is elsewhere: {swung}");
    assert!(
        lowest_all > -0.015,
        "the crawl puts the body under the ground: {lowest_all}"
    );
}

/// A character told its body walks plays the `walk` clip: at a known frame the palette the
/// renderer hands over is the clip's pose under the posture, as the maths gives it; the
/// lowest vertex of the body under that palette is on the ground, and the top of the head is
/// drawn where the maths puts it.
#[test]
fn a_walking_character_plays_the_walk_clip() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    let bytes = body();
    r.provide_asset(BODY, bytes.clone());
    let data = parse(&bytes);
    let rig = data.rig.as_ref().expect("the body has a rig");
    let set = rig
        .locomotion
        .as_ref()
        .expect("the body has locomotion clips");
    let walk = set
        .clips()
        .iter()
        .find(|c| c.name == "walk")
        .expect("the walk clip");
    let period = f64::from(walk.duration);
    assert!(
        (period - 0.9375).abs() < 1e-4,
        "the walk cycle {period} s: two steps of 0.75 m at 1.6 m/s"
    );
    let (mut world, hf) = flat();
    let id = add(&mut world, "Walker", BODY, true, [0.0; 3]);
    let (bare, _) = flat();
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    let empty = picture(&mut r, side(), 0.0);
    assert_eq!(r.sync(&world, Some(&hf)), body_problems());
    // Walking ahead at the clip's own speed: the body faces -Z at yaw 0.
    let forward = gamecraft_math::yaw_forward(0.0);
    let walking = BodyMotion {
        velocity: [forward.x * 1.6, 0.0, forward.z * 1.6],
        ..BodyMotion::default()
    };
    let motion = walking.motion(&Character::default(), 0.0);
    assert!((motion.speed_mps - 1.6).abs() < 1e-5 && motion.move_dir_deg.abs() < 1e-4);
    r.set_bodies(BTreeMap::from([(id, walking)]));
    // Sixteen frames at 60 a second: the first enters the walk without advancing its clock,
    // the other fifteen run it to 0.25 s (phase 4/15 of the 0.9375 s cycle: the left foot in
    // its stance, the right one in the air).
    let frames = 16;
    for k in 1..=frames {
        drop(picture(&mut r, side(), f64::from(k) / 60.0));
    }
    let shown = picture(&mut r, side(), f64::from(frames) / 60.0);
    let palette = r.character_palette(id).expect("posed").to_vec();
    assert_eq!(palette.len(), 74);
    let t = 0.25;
    let expected = rig
        .skeleton
        .in_posture(&Pose::from_clip(&rig.skeleton.rig, walk, t), &motion)
        .palette(&rig.skeleton);
    for (a, b) in palette.iter().zip(&expected) {
        let d = (*a - *b).to_cols_array();
        assert!(
            d.iter().all(|x| x.abs() < 2e-4),
            "the palette at 0.25 s of the walk: {d:?}"
        );
    }
    // The lowest vertex of the body under the palette handed over: on the ground.
    let prim = &data.prims[0];
    let mut lowest = f32::INFINITY;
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
    println!("walking at phase 4/15 (0.25 s): lowest vertex {lowest:+.4} m");
    assert!(
        lowest > -0.005 && lowest < 0.01,
        "the feet on the ground: {lowest}"
    );
    // The top of the head in the picture is where the maths puts it.
    let mask = Mask::of(&shown, &empty, ground_row() - 6).expect("drawn");
    let top = rig
        .skeleton
        .in_posture(&Pose::from_clip(&rig.skeleton.rig, walk, t), &motion)
        .head_top(&rig.skeleton)
        .expect("the head's top");
    let (_, y) = pixel(&side(), [top.x as f64, top.y as f64, top.z as f64]);
    println!(
        "walk: mask {mask:?} ({} x {}), head top {top:?} at row {y}",
        mask.width(),
        mask.height()
    );
    assert!(
        (y - mask.y0 as f64).abs() <= 4.0,
        "row {} against {y}",
        mask.y0
    );
}

/// A character wears a garment skinned on its skeleton and a rigid helmet on a bone socket:
/// the garment is a skinned item drawn in the wearer's frame with the wearer's palette (one
/// more skinned item, nothing to pose of its own), the body region it hides is not drawn, and
/// the helmet follows the head: crouched, the top of what is drawn comes down with it.
#[test]
fn gear_follows_the_wearer() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    let bytes = body();
    let vest = vest();
    let helmet = helmet();
    let data = parse(&vest);
    assert!(data.wearable, "the vest is worn on the canonical skeleton");
    assert!(data.rig.is_none(), "and has no clips of its own");
    assert_eq!(data.gear_hides, ["body_torso"]);
    assert_eq!(data.skins[0].joints.len(), 74);
    r.provide_asset(BODY, bytes.clone());
    r.provide_asset("characters/vest.glb", vest.clone());
    r.provide_asset("models/helmet.glb", helmet.clone());
    let (mut world, hf) = flat();
    let mut sockets = measured(BODY, &bytes);
    for (asset, own) in measured("characters/vest.glb", &vest) {
        sockets.insert(asset, own);
    }
    for (asset, own) in measured("models/helmet.glb", &helmet) {
        sockets.insert(asset, own);
    }
    world.set_model_sockets(sockets);
    assert_eq!(
        world.all_model_sockets()[BODY]["head"].joint.as_deref(),
        Some("head"),
        "the head socket lies under the head joint"
    );
    let mut model = Model::of(BODY);
    model.attachments = vec![
        gamecraft_world::attachments::Attachment::new("chest", "characters/vest.glb"),
        gamecraft_world::attachments::Attachment::new("head", "models/helmet.glb"),
    ];
    let id = world
        .add_entity(EntityDraft {
            name: "Dressed".into(),
            components: vec![
                Component::Character(Character::default()),
                Component::Model(model),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let (mut bare, _) = flat();
    bare.set_model_sockets(world.all_model_sockets().clone());
    let problems = r.sync(&world, Some(&hf));
    println!("dressed: {problems:?}");
    assert_eq!(
        problems,
        body_problems(),
        "the vest is posed by the wearer: not said"
    );
    assert_eq!(r.skinned_items(), 2, "the body's item and the vest's");
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    let empty = picture(&mut r, side(), 0.0);
    assert_eq!(r.sync(&world, Some(&hf)), body_problems());
    let standing = picture(&mut r, side(), 0.0);
    let stand = Mask::of(&standing, &empty, ground_row() - 6).expect("drawn");
    println!(
        "dressed, standing: {stand:?} ({} x {})",
        stand.width(),
        stand.height()
    );
    // The helmet's crown, 0.16 m over the head's top, is the top of the picture's body.
    let (_, helmet_top) = pixel(&side(), [0.0, 1.96, 0.0]);
    assert!(
        (helmet_top - stand.y0 as f64).abs() <= 4.0,
        "the helmet's top at row {helmet_top}, drawn from {}",
        stand.y0
    );
    // Crouched: after the crossfade the head, the helmet and the vest come down with it.
    r.set_bodies(BTreeMap::from([(id, posed(0.55, 0.0))]));
    let mut crouched = None;
    for k in 1..=4 {
        crouched = Some(picture(&mut r, side(), 0.1 * f64::from(k)));
    }
    let crouch =
        Mask::of(&crouched.expect("four pictures"), &empty, ground_row() - 6).expect("drawn");
    println!(
        "dressed, crouched: {crouch:?} ({} x {})",
        crouch.width(),
        crouch.height()
    );
    assert!(
        crouch.y0 > stand.y0 + 20,
        "the helmet came down with the head: row {} against {}",
        crouch.y0,
        stand.y0
    );
    assert!(crouch.height() < stand.height());
}

/// A garment of two skinned primitives under two materials is two items of one skin, and each
/// takes the wearer's palette once per instance: nothing is refused (a coat of twelve prims
/// said "instance 1 of an item with 1" at every frame), and when the instance list changes
/// the items are given their matrices again: they move with their wearer.
#[test]
fn a_garment_of_several_prims_is_posed_in_each_of_its_items() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    let bytes = body();
    let coat = coat();
    let data = parse(&coat);
    assert!(data.wearable, "the coat is worn on the canonical skeleton");
    assert_eq!(data.gear_hides, ["body_torso"]);
    r.provide_asset(BODY, bytes.clone());
    r.provide_asset("characters/coat.glb", coat.clone());
    let (mut world, hf) = flat();
    let mut sockets = measured(BODY, &bytes);
    for (asset, own) in measured("characters/coat.glb", &coat) {
        sockets.insert(asset, own);
    }
    world.set_model_sockets(sockets);
    let mut model = Model::of(BODY);
    model.attachments = vec![gamecraft_world::attachments::Attachment::new(
        "chest",
        "characters/coat.glb",
    )];
    let id = world
        .add_entity(EntityDraft {
            name: "Coated".into(),
            components: vec![
                Component::Character(Character::default()),
                Component::Model(model),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    // The same character without the coat: what the coat adds to a picture is its own.
    let mut plain = world.clone();
    let bare = plain.entity_mut(id).unwrap();
    bare.model_mut().unwrap().attachments.clear();
    assert_eq!(r.sync(&world, Some(&hf)), body_problems());
    let coated_standing = picture(&mut r, side(), 0.0);
    println!("coated, standing: {:?}", coated_standing.problems);
    assert_eq!(
        coated_standing.problems,
        body_problems(),
        "the coat's two items each take the wearer's palette once: nothing is refused"
    );
    assert_eq!(r.skinned_items(), 3, "the body's item and the coat's two");
    assert_eq!(r.sync(&plain, Some(&hf)), body_problems());
    let plain_standing = picture(&mut r, side(), 0.0);
    // The wearer moves a metre to its left: the lists change, matrices and palettes go
    // together, and the coat comes along.
    for w in [&mut world, &mut plain] {
        w.entity_mut(id).unwrap().position = [0.0, 0.0, 1.0];
    }
    assert_eq!(r.sync(&world, Some(&hf)), body_problems());
    let coated_moved = picture(&mut r, side(), 0.1);
    assert_eq!(coated_moved.problems, body_problems());
    assert_eq!(r.sync(&plain, Some(&hf)), body_problems());
    let plain_moved = picture(&mut r, side(), 0.1);
    let coat_in = |coated: &Picture, bare: &Picture| {
        Mask::of(coated, bare, ground_row() - 6).expect("the coat is drawn")
    };
    let standing = coat_in(&coated_standing, &plain_standing);
    let moved = coat_in(&coated_moved, &plain_moved);
    let centre = |m: &Mask| (m.x0 + m.x1) as f64 / 2.0;
    let (x0, _) = pixel(&side(), [0.0, 1.3, 0.0]);
    let (x1, _) = pixel(&side(), [0.0, 1.3, 1.0]);
    let shift = centre(&moved) - centre(&standing);
    println!(
        "the coat standing {standing:?} (centre column {}), moved {moved:?} (centre {}): \
         {} px, the wearer's column {x0} then {x1}",
        centre(&standing),
        centre(&moved),
        shift
    );
    assert!(
        (shift - (x1 - x0)).abs() <= 4.0,
        "the coat moved as far as its wearer: {shift} px against the wearer's {}",
        x1 - x0
    );
}

/// The character the camera looks through keeps its body in its skinned item, drawn without
/// its head and neck (`characters.md`, since 2026-12-04; before, it was left out): both bodies
/// are instances, the viewer's head is not in the picture, and nothing is said.
#[test]
fn a_hidden_character_is_drawn_without_its_head() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    r.provide_asset(BODY, body());
    let (mut world, hf) = flat();
    let player = add(&mut world, "Player", BODY, true, [0.0; 3]);
    add(&mut world, "Other", BODY, true, [3.0, 0.0, 0.0]);
    assert_eq!(r.sync(&world, Some(&hf)), body_problems());
    r.set_hidden_character(Some(player));
    assert_eq!(r.sync(&world, Some(&hf)), body_problems());
    let camera = front();
    let through = picture(&mut r, camera, 0.0);
    let stats = r.count_models(&camera, 4.0 / 3.0);
    let body = stats
        .iter()
        .find(|m| m.asset == BODY)
        .expect("the body's row");
    assert_eq!(
        body.instances, 2,
        "the viewer's body stays an instance, its head shrunk away"
    );
    r.set_hidden_character(None);
    assert_eq!(r.sync(&world, Some(&hf)), body_problems());
    let both = picture(&mut r, camera, 0.0);
    let stats = r.count_models(&camera, 4.0 / 3.0);
    assert_eq!(stats.iter().find(|m| m.asset == BODY).unwrap().instances, 2);
    let head = differing(&through, &both);
    println!("the viewer's head: {head} pixels differ");
    assert!(
        head > 200,
        "the player's head is in the picture again: {head} pixels"
    );
}
