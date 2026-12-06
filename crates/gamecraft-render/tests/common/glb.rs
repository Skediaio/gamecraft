//! Boxes for a GLB built in code: accessors appended to a file's binary chunk, and a box
//! mesh with or without a skin's weights (every vertex bound to one joint), as the gear tests
//! dress the mannequin with (`common/skinned.rs`, `common/soldier.rs` and
//! `common/first_person.rs`).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use serde_json::{Value, json};

const U16: u32 = 5123;
const F32: u32 = 5126;

/// Appends an accessor of `f32` values to a GLB's JSON and binary chunk (a new buffer view at
/// the end of the chunk), and gives its index.
pub fn accessor(
    doc: &mut Value,
    bin: &mut Vec<u8>,
    kind: &str,
    count: usize,
    values: &[f32],
) -> usize {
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
pub fn accessor_u16(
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
pub fn box_mesh(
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
