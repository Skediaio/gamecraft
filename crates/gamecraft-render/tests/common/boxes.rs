//! A weapon of boxes built in code (`tests/weapon_states.rs`, `tests/reload_anim.rs`): a
//! receiver, a magazine under it, a charging handle on its left and a grip, the sockets the hold
//! and a reload need, and no clip; and the same with what a file may say of how hands hold it.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_project::model::split_glb;
use gamecraft_project::textures::pack_glb;
use serde_json::{Value, json};

/// The triangles of a box standing on a node's origin: `size` (width, height, depth), its
/// bottom face at the origin.
fn box_positions(size: [f64; 3]) -> Vec<[f32; 3]> {
    let mut positions: Vec<[f32; 3]> = Vec::new();
    for axis in 0..3 {
        for sign in [0.0, 1.0] {
            let (a, b) = match axis {
                0 => (1, 2),
                1 => (2, 0),
                _ => (0, 1),
            };
            let corner = |u: f64, v: f64| {
                let mut p = [0.0; 3];
                p[axis] = (sign - 0.5) * size[axis];
                p[a] = (u - 0.5) * size[a];
                p[b] = (v - 0.5) * size[b];
                p[1] += size[1] * 0.5;
                p.map(|c| c as f32)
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
            positions.extend(quad);
        }
    }
    positions
}

/// A GLB of boxes, each at a node: (name, size, colour, translation), and the sockets, empty
/// nodes: (name, translation, rotation `[x, y, z, w]`).
pub type Boxed = (&'static str, [f64; 3], [f64; 4], [f64; 3]);
pub type Plugged = (&'static str, [f64; 3], [f64; 4]);

pub fn boxes_glb(parts: &[Boxed], sockets: &[Plugged]) -> Vec<u8> {
    let mut bin = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let mut materials = Vec::new();
    let mut meshes = Vec::new();
    let mut nodes = Vec::new();
    for (i, (_, size, colour, at)) in parts.iter().enumerate() {
        let positions = box_positions(*size);
        let offset = bin.len();
        for p in &positions {
            for v in p {
                bin.extend_from_slice(&v.to_le_bytes());
            }
        }
        views.push(json!({"buffer": 0, "byteOffset": offset, "byteLength": bin.len() - offset}));
        accessors.push(json!({
            "bufferView": i, "componentType": 5126, "count": positions.len(), "type": "VEC3",
            "min": [-size[0] * 0.5, 0.0, -size[2] * 0.5],
            "max": [size[0] * 0.5, size[1], size[2] * 0.5],
        }));
        materials.push(
            json!({"name": format!("paint{i}"), "pbrMetallicRoughness": {
            "baseColorFactor": colour, "metallicFactor": 0.1, "roughnessFactor": 0.8}}),
        );
        meshes.push(json!({"primitives": [{"attributes": {"POSITION": i}, "material": i}]}));
        nodes.push(json!({"name": parts[i].0, "mesh": i, "translation": at}));
    }
    for (name, at, rotation) in sockets {
        nodes.push(json!({"name": name, "translation": at, "rotation": rotation}));
    }
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": (0..nodes.len()).collect::<Vec<_>>()}],
        "nodes": nodes,
        "meshes": meshes,
        "materials": materials,
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": views,
        "accessors": accessors,
    });
    pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// A rifle of boxes in the example weapon's measures: the grip at `socket_grip_r`, the
/// handguard socket turned as the example's, the magazine's top at the well, the charging
/// handle on the left; no clip at all.
pub fn box_weapon() -> Vec<u8> {
    boxes_glb(
        &[
            (
                "receiver",
                [0.04, 0.06, 0.40],
                [0.15, 0.16, 0.17, 1.0],
                [0.0, 0.09, -0.05],
            ),
            (
                "magazine",
                [0.03, 0.20, 0.05],
                [0.35, 0.12, 0.08, 1.0],
                [0.0, -0.11, -0.08],
            ),
            (
                "charging_handle",
                [0.03, 0.02, 0.04],
                [0.5, 0.5, 0.5, 1.0],
                [-0.045, 0.12, -0.06],
            ),
            (
                "grip",
                [0.03, 0.09, 0.05],
                [0.1, 0.1, 0.1, 1.0],
                [0.0, -0.04, 0.045],
            ),
        ],
        &[
            ("socket_grip_r", [0.0, 0.05, 0.045], [0.0, 0.0, 0.0, 1.0]),
            (
                "socket_handguard",
                [0.0, 0.09, -0.25],
                [-0.5, -0.5, 0.5, 0.5],
            ),
            (
                "socket_magazine_well",
                [0.0, 0.09, -0.08],
                [0.0, 0.0, 0.0, 1.0],
            ),
            (
                "socket_charging_handle",
                [-0.03, 0.13, -0.04],
                [0.0, 0.0, 0.0, 1.0],
            ),
            ("socket_sight", [0.0, 0.17, 0.05], [0.0, 0.0, 0.0, 1.0]),
            ("socket_muzzle", [0.0, 0.12, -0.25], [0.0, 0.0, 0.0, 1.0]),
        ],
    )
}

/// The frame of the left palm on the magazine in its well and on the charging handle at its
/// rest, for a weapon of [`box_weapon`]'s measures: a place and a turning in the weapon's own
/// axes, as `tools/characters/reload_clip.py` has them.
pub const MAGAZINE_GRIP: Plugged = (
    "socket_magazine_grip",
    [-0.02, -0.03, -0.08],
    [
        -core::f64::consts::FRAC_1_SQRT_2,
        0.0,
        0.0,
        core::f64::consts::FRAC_1_SQRT_2,
    ],
);
pub const HANDLE_GRIP: Plugged = (
    "socket_handle_grip",
    [-0.06, 0.13, -0.04],
    [
        -core::f64::consts::FRAC_1_SQRT_2,
        0.0,
        0.0,
        core::f64::consts::FRAC_1_SQRT_2,
    ],
);

/// The GLB `bytes` with the sockets `more` added, `hold` as the hold it declares and, by the
/// name of a node, what the node's `extras.gamecraft` says.
pub fn held_as(bytes: &[u8], more: &[Plugged], hold: &Value, said: &[(&str, Value)]) -> Vec<u8> {
    let (doc, bin) = split_glb(bytes).unwrap();
    let mut doc: Value = serde_json::from_slice(doc).unwrap();
    let nodes = doc["nodes"].as_array_mut().unwrap();
    let first = nodes.len();
    for (name, at, rotation) in more {
        nodes.push(json!({"name": name, "translation": at, "rotation": rotation}));
    }
    let added = nodes.len();
    let on = |nodes: &mut Vec<Value>, name: &str, key: &str, value: &Value| {
        let node = nodes
            .iter_mut()
            .find(|n| n["name"] == json!(name))
            .unwrap_or_else(|| panic!("no node {name}"));
        node["extras"]["gamecraft"][key] = value.clone();
    };
    if !hold.is_null() {
        on(nodes, "socket_grip_r", "hold", hold);
    }
    for (name, fingers) in said {
        on(nodes, name, "fingers", fingers);
    }
    let roots = doc["scenes"][0]["nodes"].as_array_mut().unwrap();
    roots.extend((first..added).map(|n| json!(n)));
    pack_glb(&serde_json::to_vec(&doc).unwrap(), bin).unwrap()
}
