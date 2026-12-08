//! Boxes for a GLB built in code: accessors appended to a file's binary chunk, the sides of a
//! box wound counter-clockwise seen from outside (the one helper the render tests build their
//! unit cubes with), and a box mesh with or without a skin's weights (every vertex bound to one
//! joint), as the gear tests dress the mannequin with (`common/skinned.rs`,
//! `common/soldier.rs` and `common/first_person.rs`).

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

// ---- the sides of a box -------------------------------------------------------------------------
// The renderer takes counter-clockwise as the front of a triangle and culls the back faces of
// a single-sided material, so a test model's side shows as a full square only when both its
// triangles run counter-clockwise to a viewer outside. Whether a corner order is that depends
// on the side: its two in-face axes are a and c with a cross c the side's axis, so a corner
// order that is counter-clockwise on the high side of an axis is clockwise on the low side.
// `tests/cube_winding.rs` proves it, also of `box_mesh`.

/// The sides of a box, in the order they are listed: -x, +x, -y, +y, -z, +z.
pub const SIDES: usize = 6;

/// The side of `axis` that is its high side or its low one.
pub const fn side(axis: usize, high: bool) -> usize {
    if high { 2 * axis + 1 } else { 2 * axis }
}

/// The axis of side `face` (0 x, 1 y, 2 z) and whether it is the high side of that axis.
pub fn face_axis(face: usize) -> (usize, bool) {
    assert!(
        face < SIDES,
        "a box has {SIDES} sides: there is no side {face}"
    );
    (face / 2, face % 2 == 1)
}

/// The unit normal that points out of side `face` of a box.
pub fn face_normal(face: usize) -> [f32; 3] {
    let (axis, high) = face_axis(face);
    let mut n = [0.0; 3];
    n[axis] = if high { 1.0 } else { -1.0 };
    n
}

/// The point of side `face` of the box from `lo` to `hi` at (u, v): u along the axis after
/// the side's and v along the one after that (their cross product is the side's axis), each
/// from 0 at `lo` to 1 at `hi`.
fn face_corner(lo: [f32; 3], hi: [f32; 3], face: usize, u: f32, v: f32) -> [f32; 3] {
    let (axis, high) = face_axis(face);
    let (a, c) = ((axis + 1) % 3, (axis + 2) % 3);
    let mut p = [0.0; 3];
    p[axis] = if high { hi[axis] } else { lo[axis] };
    p[a] = lo[a] + u * (hi[a] - lo[a]);
    p[c] = lo[c] + v * (hi[c] - lo[c]);
    p
}

/// The four corners of side `face` of the box from `lo` to `hi`, in order round the side and
/// counter-clockwise to a viewer outside it: the side's first triangle (`q0 q1 q2`, by the
/// right-hand rule) faces out of the box. Seen from outside, u and v run one way round the
/// high side of an axis and the other way round its low side.
pub fn face_quad(lo: [f32; 3], hi: [f32; 3], face: usize) -> [[f32; 3]; 4] {
    if face_axis(face).1 {
        [
            face_corner(lo, hi, face, 0.0, 0.0),
            face_corner(lo, hi, face, 1.0, 0.0),
            face_corner(lo, hi, face, 1.0, 1.0),
            face_corner(lo, hi, face, 0.0, 1.0),
        ]
    } else {
        [
            face_corner(lo, hi, face, 0.0, 0.0),
            face_corner(lo, hi, face, 0.0, 1.0),
            face_corner(lo, hi, face, 1.0, 1.0),
            face_corner(lo, hi, face, 1.0, 0.0),
        ]
    }
}

/// Side `face` of the box from `lo` to `hi` as two triangles, a triangle list of six vertices:
/// [`face_quad`] as `q0 q1 q2 q0 q2 q3`, both facing out of the box.
pub fn face_triangles(lo: [f32; 3], hi: [f32; 3], face: usize) -> [[f32; 3]; 6] {
    let [q0, q1, q2, q3] = face_quad(lo, hi, face);
    [q0, q1, q2, q0, q2, q3]
}

/// The box from `lo` to `hi` as a triangle list: its [`SIDES`] sides in order, two triangles
/// each (36 vertices, 12 triangles).
pub fn box_triangles(lo: [f32; 3], hi: [f32; 3]) -> Vec<[f32; 3]> {
    (0..SIDES)
        .flat_map(|face| face_triangles(lo, hi, face))
        .collect()
}

/// `count` unit cubes side by side along x from the origin, each from y = 0 to 1 and from z = 0
/// to 1 (the row spans x from 0 to `count`): as a triangle list, 36 vertices a cube.
pub fn cube_row(count: usize) -> Vec<[f32; 3]> {
    (0..count)
        .flat_map(|b| {
            let x = b as f32;
            box_triangles([x, 0.0, 0.0], [x + 1.0, 1.0, 1.0])
        })
        .collect()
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
