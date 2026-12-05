//! Small glTF models built in the test: a GLB (or a `.gltf` with its files beside it) with one
//! textured triangle, its image embedded, beside it, or in its buffer file; and a skinned plank
//! with two joints, a socket under one of them and an animation.

use serde_json::{Value, json};

/// A GLB of a skinned plank: a box from the origin to (2, 0.2, 0.1) bound to two joints
/// (`joint_a`, `joint_b` moved 1 m up) of the skin `PlankSkin`, whose inverse bind matrices are
/// the inverses of the joints' rest transforms (the usual export: the bind pose is the rest
/// pose); a socket `socket_hand` 0.5 m along the plank under joint B; and one animation, `nod`,
/// that moves joint B (keys at 0 s and 1.5 s).
pub fn skinned_plank() -> Vec<u8> {
    let f32s = |values: &[f32]| {
        values
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<_>>()
    };
    let u16s = |values: &[u16]| {
        values
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<_>>()
    };
    let corners: [[f32; 3]; 8] = [
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 0.2, 0.0],
        [0.0, 0.2, 0.0],
        [0.0, 0.0, 0.1],
        [2.0, 0.0, 0.1],
        [2.0, 0.2, 0.1],
        [0.0, 0.2, 0.1],
    ];
    let faces: [u16; 36] = [
        0, 1, 5, 0, 5, 4, 3, 7, 6, 3, 6, 2, 0, 3, 2, 0, 2, 1, 4, 5, 6, 4, 6, 7, 0, 4, 7, 0, 7, 3,
        1, 2, 6, 1, 6, 5,
    ];
    let mut bin = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    // Appends the bytes of an accessor; a position accessor carries its bounds.
    let mut push = |bytes: &[u8],
                    component: u32,
                    kind: &str,
                    count: usize,
                    bounds: Option<([f32; 3], [f32; 3])>|
     -> usize {
        let at = bin.len();
        bin.extend_from_slice(bytes);
        views.push(json!({"buffer": 0, "byteOffset": at, "byteLength": bytes.len()}));
        let mut accessor = json!({
            "bufferView": views.len() - 1, "componentType": component, "count": count, "type": kind,
        });
        if let Some((min, max)) = bounds {
            accessor["min"] = json!(min);
            accessor["max"] = json!(max);
        }
        accessors.push(accessor);
        accessors.len() - 1
    };
    let mut positions = Vec::new();
    let mut joints = Vec::new();
    let mut weights = Vec::new();
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for c in &corners {
        positions.extend_from_slice(c);
        // The share of joint B grows from 0 at x = 0 to 0.75 at x = 2.
        let b = 0.75 * c[0] / 2.0;
        joints.extend_from_slice(&[0u16, 1, 0, 0]);
        weights.extend_from_slice(&[1.0 - b, b, 0.0, 0.0]);
        for k in 0..3 {
            lo[k] = lo[k].min(c[k]);
            hi[k] = hi[k].max(c[k]);
        }
    }
    let position = push(&f32s(&positions), 5126, "VEC3", 8, Some((lo, hi)));
    let joints0 = push(&u16s(&joints), 5123, "VEC4", 8, None);
    let weights0 = push(&f32s(&weights), 5126, "VEC4", 8, None);
    let indices = push(&u16s(&faces), 5123, "SCALAR", 36, None);
    // The inverse bind matrices: the identity for joint A, the inverse of joint B's 1 m up.
    let ibm_b = [
        1.0f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 1.0,
    ];
    let identity = [
        1.0f32, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];
    let ibms = push(
        &f32s(&identity.iter().chain(&ibm_b).copied().collect::<Vec<_>>()),
        5126,
        "MAT4",
        2,
        None,
    );
    let times = push(&f32s(&[0.0, 1.5]), 5126, "SCALAR", 2, None);
    let keys = push(
        &f32s(&[0.0, 1.0, 0.0, 0.0, 1.2, 0.0]),
        5126,
        "VEC3",
        2,
        None,
    );
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [
            {"name": "Armature", "children": [1, 2, 3]},
            {"name": "joint_a"},
            {"name": "joint_b", "translation": [0.0, 1.0, 0.0], "children": [4]},
            {"name": "Plank", "mesh": 0, "skin": 0},
            {"name": "socket_hand", "translation": [0.5, 0.0, 0.0]},
        ],
        "meshes": [{"primitives": [{
            "attributes": {"POSITION": position, "JOINTS_0": joints0, "WEIGHTS_0": weights0},
            "indices": indices,
        }]}],
        "skins": [{"name": "PlankSkin", "joints": [1, 2], "inverseBindMatrices": ibms}],
        "animations": [{
            "name": "nod",
            "channels": [{"sampler": 0, "target": {"node": 2, "path": "translation"}}],
            "samplers": [{"input": times, "output": keys, "interpolation": "LINEAR"}],
        }],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": views,
        "accessors": accessors,
    });
    glb(&serde_json::to_vec(&doc).unwrap(), &bin)
}

/// The bytes of the first image embedded in the demo GLB `glb`.
pub fn embedded_image(glb: &[u8]) -> Vec<u8> {
    let word = |at: usize| -> usize {
        u32::from_le_bytes([glb[at], glb[at + 1], glb[at + 2], glb[at + 3]]) as usize
    };
    assert_eq!(&glb[..4], b"glTF", "not a GLB");
    let json_len = word(12);
    let doc: Value = serde_json::from_slice(&glb[20..20 + json_len]).unwrap();
    let view = &doc["bufferViews"][doc["images"][0]["bufferView"].as_u64().unwrap() as usize];
    let at = view["byteOffset"].as_u64().unwrap() as usize;
    let len = view["byteLength"].as_u64().unwrap() as usize;
    let bin = 20 + json_len + 8;
    glb[bin + at..bin + at + len].to_vec()
}

/// The bytes of a one-triangle model's buffer: positions (three `f32` vectors), indices (three
/// `u16`) and `image`, each a buffer view over buffer `buffer` (the image's view last).
fn triangle(image: &[u8], buffer: usize) -> (Vec<Value>, Vec<u8>) {
    let mut positions = Vec::new();
    for f in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        positions.extend_from_slice(&f.to_le_bytes());
    }
    let mut indices = Vec::new();
    for i in [0u16, 1, 2] {
        indices.extend_from_slice(&i.to_le_bytes());
    }
    let mut bin = Vec::new();
    let mut view = |bytes: &[u8], target: u32| -> Value {
        let at = bin.len();
        bin.extend_from_slice(bytes);
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let mut v = json!({"buffer": buffer, "byteOffset": at, "byteLength": bytes.len()});
        if target != 0 {
            v["target"] = json!(target);
        }
        v
    };
    let views = vec![
        view(&positions, 34962),
        view(&indices, 34963),
        view(image, 0),
    ];
    (views, bin)
}

/// The document of a model with one material whose base colour is image 0, named `name`, over
/// the buffer views `views`; the caller sets `buffers` and `images`.
fn document(views: Vec<Value>, name: &str) -> Value {
    json!({
        "asset": {"version": "2.0"},
        "bufferViews": views,
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
             "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 0.0]},
            {"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}
        ],
        "materials": [{"name": "wall", "pbrMetallicRoughness": {
            "baseColorTexture": {"index": 0}, "metallicFactor": 0.0, "roughnessFactor": 0.9}}],
        "textures": [{"source": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "indices": 1, "material": 0}]}],
        "nodes": [{"mesh": 0, "name": name}],
        "scenes": [{"nodes": [0]}],
        "scene": 0
    })
}

/// A GLB from its JSON chunk and its binary chunk (none when `bin` is empty).
pub fn glb(json: &[u8], bin: &[u8]) -> Vec<u8> {
    let pad = |n: usize| (4 - n % 4) % 4;
    let bin_chunk = if bin.is_empty() {
        0
    } else {
        8 + bin.len() + pad(bin.len())
    };
    let total = 12 + 8 + json.len() + pad(json.len()) + bin_chunk;
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&((json.len() + pad(json.len())) as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(json);
    out.extend(std::iter::repeat_n(b' ', pad(json.len())));
    if !bin.is_empty() {
        out.extend_from_slice(&((bin.len() + pad(bin.len())) as u32).to_le_bytes());
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(bin);
        out.extend(std::iter::repeat_n(0, pad(bin.len())));
    }
    out
}

/// A GLB with one textured triangle whose image is embedded, named `name`.
pub fn glb_with_image(image: &[u8], name: &str) -> Vec<u8> {
    let (views, bin) = triangle(image, 0);
    let mut doc = document(views, name);
    doc["buffers"] = json!([{"byteLength": bin.len()}]);
    doc["images"] = json!([{"bufferView": 2, "mimeType": mime_of(image)}]);
    glb(&serde_json::to_vec(&doc).unwrap(), &bin)
}

/// A GLB with a JSON chunk only: one textured triangle whose geometry is the file `bin_uri`
/// beside it and whose image is the file `image_uri` beside it, named `name`; and the buffer's
/// bytes.
pub fn glb_json_only(image_uri: &str, bin_uri: &str, name: &str) -> (Vec<u8>, Vec<u8>) {
    let (mut views, bin) = triangle(&[], 0);
    views.truncate(2);
    let mut doc = document(views, name);
    doc["buffers"] = json!([{"uri": bin_uri, "byteLength": bin.len()}]);
    doc["images"] = json!([{"uri": image_uri}]);
    (glb(&serde_json::to_vec(&doc).unwrap(), &[]), bin)
}

/// A `.gltf` document (pretty text) whose image and buffer are the files `image_uri` and
/// `bin_uri` beside it, named `name`; and its buffer's bytes.
pub fn gltf_with_files(image_uri: &str, bin_uri: &str, name: &str) -> (String, Vec<u8>) {
    let (mut views, bin) = triangle(&[], 0);
    views.truncate(2);
    let mut doc = document(views, name);
    doc["buffers"] = json!([{"uri": bin_uri, "byteLength": bin.len()}]);
    doc["images"] = json!([{"uri": image_uri}]);
    (serde_json::to_string_pretty(&doc).unwrap(), bin)
}

/// A `.gltf` document (pretty text) whose one buffer file `bin_uri` holds the geometry and the
/// image, named `name`; and the buffer's bytes.
pub fn gltf_with_image_in_buffer(image: &[u8], bin_uri: &str, name: &str) -> (String, Vec<u8>) {
    let (views, bin) = triangle(image, 0);
    let mut doc = document(views, name);
    doc["buffers"] = json!([{"uri": bin_uri, "byteLength": bin.len()}]);
    doc["images"] = json!([{"bufferView": 2, "mimeType": mime_of(image)}]);
    (serde_json::to_string_pretty(&doc).unwrap(), bin)
}

/// The MIME type an image's first bytes say (PNG, else JPEG).
pub fn mime_of(image: &[u8]) -> &'static str {
    if image.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else {
        "image/jpeg"
    }
}

/// A GLB of named nodes over one small quad (two triangles, so the file is a model the engine
/// reads): `(name, translation)`, each at its translation; a node named `socket_*` shows
/// nothing, as a socket is a point. What a vehicle's model is checked against, by name.
pub fn named_nodes_glb(nodes: &[(&str, [f64; 3])]) -> Vec<u8> {
    let mut bin = Vec::new();
    for v in [
        0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0,
    ] {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    let nodes: Vec<Value> = nodes
        .iter()
        .map(|(name, at)| {
            let mut node = json!({"name": name, "translation": at});
            if !name.starts_with("socket_") {
                node["mesh"] = json!(0);
            }
            node
        })
        .collect();
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": (0..nodes.len()).collect::<Vec<usize>>()}],
        "nodes": nodes,
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [{"buffer": 0, "byteLength": bin.len(), "target": 34962}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3",
                       "min": [0.0, 0.0, 0.0], "max": [1.0, 0.0, 1.0]}],
    });
    glb(&serde_json::to_vec(&doc).unwrap(), &bin)
}
