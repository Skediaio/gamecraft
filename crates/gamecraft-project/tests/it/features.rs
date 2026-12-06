//! What a glTF file may assume and what the engine does with what it uses
//! (`gamecraft_project::features`, `design/projects.md`): the conventions (Y up, metres, -Z
//! forward, no conversion), a file the engine cannot draw refused with its reason (a required
//! extension it does not read, a mesh in a compression, an image as a `data:` URI), a texture
//! transform applied and shown, a transmission as thin glass, and a sentence for everything
//! left out. The models are built in the test; the one image is the demo crate's wood.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::gltf::{Mesh, Model, Node};
use gamecraft_project::features::{self, Tangents, UvTransform};
use gamecraft_project::model_check::{self, ModelReport};
use gamecraft_project::rig_check::Verdict;
use serde_json::{Value, json};

const FILE: &str = "test.glb";
const F32: u32 = 5126;
const CRATE: &[u8] = include_bytes!("../../../../examples/assets-demo/assets/models/crate.glb");

fn check(bytes: &[u8]) -> ModelReport {
    model_check::check(bytes, &|_: &str| None, None, FILE)
}

fn problems(r: &ModelReport) -> String {
    r.problems.join("\n")
}

fn notes(r: &ModelReport) -> String {
    r.notes.join("\n")
}

fn f32s(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// The demo crate's texture, a PNG.
fn wood() -> Vec<u8> {
    let word = |at: usize| {
        u32::from_le_bytes([CRATE[at], CRATE[at + 1], CRATE[at + 2], CRATE[at + 3]]) as usize
    };
    let json_len = word(12);
    let doc: Value = serde_json::from_slice(&CRATE[20..20 + json_len]).unwrap();
    let view = &doc["bufferViews"][doc["images"][0]["bufferView"].as_u64().unwrap() as usize];
    let at = view["byteOffset"].as_u64().unwrap() as usize;
    let len = view["byteLength"].as_u64().unwrap() as usize;
    let bin = 20 + json_len + 8;
    CRATE[bin + at..bin + at + len].to_vec()
}

/// A GLB under construction: a document and its binary chunk.
struct Glb {
    doc: Value,
    bin: Vec<u8>,
}

impl Glb {
    /// A document with one buffer and nothing in it yet.
    fn new() -> Glb {
        Glb {
            doc: json!({
                "asset": {"version": "2.0"},
                "scene": 0,
                "scenes": [{"nodes": []}],
                "nodes": [],
                "meshes": [],
                "accessors": [],
                "bufferViews": [],
                "buffers": [{"byteLength": 0}],
            }),
            bin: Vec::new(),
        }
    }

    /// Appends an accessor over new bytes; `extra` completes its JSON (`min`, `max`).
    fn accessor(
        &mut self,
        component: u32,
        kind: &str,
        count: usize,
        bytes: &[u8],
        extra: Value,
    ) -> usize {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let at = self.bin.len();
        self.bin.extend_from_slice(bytes);
        let view = self.doc["bufferViews"].as_array().unwrap().len();
        self.doc["bufferViews"].as_array_mut().unwrap().push(json!({
            "buffer": 0, "byteOffset": at, "byteLength": bytes.len()}));
        let index = self.doc["accessors"].as_array().unwrap().len();
        let mut accessor = json!({
            "bufferView": view, "componentType": component, "count": count, "type": kind});
        for (key, value) in extra.as_object().unwrap() {
            accessor[key] = value.clone();
        }
        self.doc["accessors"].as_array_mut().unwrap().push(accessor);
        index
    }

    /// The bytes of the file, with the buffer as long as the chunk.
    fn bytes(mut self) -> Vec<u8> {
        self.doc["buffers"][0]["byteLength"] = json!(self.bin.len().max(4));
        while self.bin.len() < 4 {
            self.bin.push(0);
        }
        gamecraft_project::textures::pack_glb(
            &serde_json::to_vec(&self.doc).unwrap(),
            Some(&self.bin),
        )
        .unwrap()
    }
}

/// The 36 corners of the unit cube standing on y = 0 (six faces, two triangles each, wound
/// counter-clockwise from outside), with a normal and a texture coordinate each.
fn cube() -> (Vec<f32>, Vec<f32>, Vec<f32>) {
    let (mut positions, mut normals, mut uvs) = (Vec::new(), Vec::new(), Vec::new());
    for (axis, sign) in [
        (0, 0.0f32),
        (0, 1.0),
        (1, 0.0),
        (1, 1.0),
        (2, 0.0),
        (2, 1.0),
    ] {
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
        let (t00, t10, t11, t01) = ([0.0f32, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]);
        let triangles: [([f32; 3], [f32; 2]); 6] = if sign == 1.0 {
            [
                (c00, t00),
                (c10, t10),
                (c11, t11),
                (c00, t00),
                (c11, t11),
                (c01, t01),
            ]
        } else {
            [
                (c00, t00),
                (c11, t11),
                (c10, t10),
                (c00, t00),
                (c01, t01),
                (c11, t11),
            ]
        };
        for (p, t) in triangles {
            positions.extend_from_slice(&p);
            uvs.extend_from_slice(&t);
            let mut n = [0.0; 3];
            n[axis] = if sign == 1.0 { 1.0 } else { -1.0 };
            normals.extend_from_slice(&n);
        }
    }
    (positions, normals, uvs)
}

/// A unit cube as one mesh named `mesh` drawn by the node `node`, over the materials
/// `materials` (the texture 0 is the crate's wood); `primitive` completes the primitive's
/// JSON (`extensions`, `targets`, `mode`), `tangents` adds a `TANGENT` attribute of `count`
/// elements (36 when `Some(36)`; fewer makes it one the engine cannot read), `image` is the
/// image's JSON (`"bufferView"` is filled in).
fn model(
    mesh: &str,
    node: &str,
    materials: Value,
    primitive: Value,
    tangents: Option<usize>,
    image: Value,
) -> Glb {
    let mut g = Glb::new();
    let (positions, normals, uvs) = cube();
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    for p in positions.chunks(3) {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let position = g.accessor(
        F32,
        "VEC3",
        36,
        &f32s(&positions),
        json!({"min": lo, "max": hi}),
    );
    let normal = g.accessor(F32, "VEC3", 36, &f32s(&normals), json!({}));
    let uv = g.accessor(F32, "VEC2", 36, &f32s(&uvs), json!({}));
    let mut attributes = json!({"POSITION": position, "NORMAL": normal, "TEXCOORD_0": uv});
    if let Some(count) = tangents {
        // An empty one keeps a view of its own (a view is never empty in glTF).
        let values: Vec<f32> = (0..count.max(1) * 4)
            .map(|i| if i % 4 == 3 { 1.0 } else { 0.0 })
            .collect();
        let tangent = g.accessor(F32, "VEC4", count, &f32s(&values), json!({}));
        attributes["TANGENT"] = json!(tangent);
    }
    let wood = wood();
    while !g.bin.len().is_multiple_of(4) {
        g.bin.push(0);
    }
    let at = g.bin.len();
    g.bin.extend_from_slice(&wood);
    let image_view = g.doc["bufferViews"].as_array().unwrap().len();
    g.doc["bufferViews"].as_array_mut().unwrap().push(json!({
        "buffer": 0, "byteOffset": at, "byteLength": wood.len()}));
    let mut image = image;
    image["bufferView"] = json!(image_view);
    g.doc["images"] = json!([image]);
    g.doc["textures"] = json!([{"source": 0}]);
    g.doc["materials"] = json!([materials]);
    let mut prim = json!({"attributes": attributes, "material": 0});
    for (key, value) in primitive.as_object().unwrap() {
        prim[key] = value.clone();
    }
    g.doc["meshes"] = json!([{"name": mesh, "primitives": [prim]}]);
    g.doc["nodes"] = json!([{"name": node, "mesh": 0}]);
    g.doc["scenes"] = json!([{"nodes": [0]}]);
    g
}

/// A material named `name` with the textures `slots` name (roles to textureInfo JSON).
fn material(name: &str, slots: &[(&str, Value)]) -> Value {
    let mut m = json!({
        "name": name,
        "pbrMetallicRoughness": {"baseColorFactor": [0.8, 0.8, 0.8, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.8},
    });
    for (role, info) in slots {
        match *role {
            "base_color" => m["pbrMetallicRoughness"]["baseColorTexture"] = info.clone(),
            "metallic_roughness" => {
                m["pbrMetallicRoughness"]["metallicRoughnessTexture"] = info.clone();
            }
            "normal" => m["normalTexture"] = info.clone(),
            "occlusion" => m["occlusionTexture"] = info.clone(),
            "emissive" => m["emissiveTexture"] = info.clone(),
            _ => panic!("no such slot {role}"),
        }
    }
    m
}

fn plain() -> Value {
    material("wall", &[("base_color", json!({"index": 0}))])
}

/// The conventions: a node 1 m up and 1 m forward is 1 m up and 1 m forward in the engine, in
/// metres, with nothing converted (Y up, -Z forward are the engine's own).
#[test]
fn a_node_one_metre_up_and_one_metre_forward_is_where_the_file_puts_it() {
    let model = Model::new(
        &[Mesh(1)],
        vec![
            Node::new("Forward", None).at(0.0, 0.0, -1.0).children(&[1]),
            Node::new("Up", Some(0)).at(0.0, 1.0, 0.0),
        ],
        &[0],
    );
    let s = model.inspect().unwrap();
    assert_eq!(s.bounds.min, [0.0, 1.0, -1.0], "{:?}", s.bounds);
    assert_eq!(s.bounds.max, [1.0, 2.0, 0.0], "{:?}", s.bounds);
    assert_eq!(
        s.node_parts.get("Up").map(|p| p.position),
        Some([0.0, 1.0, -1.0])
    );
    assert_eq!(s.size_m(), 3.0f64.sqrt(), "a metre is a metre");
}

/// A required extension the engine does not read keeps the model from being drawn: refused by
/// every reader, with the extension and the way out.
#[test]
fn a_required_extension_the_engine_does_not_read_refuses_the_model() {
    let mut g = model(
        "Body",
        "Box",
        plain(),
        json!({}),
        None,
        json!({"mimeType": "image/png"}),
    );
    g.doc["extensionsUsed"] = json!(["KHR_draco_mesh_compression"]);
    g.doc["extensionsRequired"] = json!(["KHR_draco_mesh_compression"]);
    let bytes = g.bytes();
    let r = check(&bytes);
    assert_eq!(r.verdict, Verdict::Refused, "{}", problems(&r));
    assert!(!r.readable);
    let said = problems(&r);
    assert!(
        said.contains(FILE)
            && said.contains("requires the extension `KHR_draco_mesh_compression`")
            && said.contains("export it without it")
            && said.contains("magenta"),
        "{said}"
    );
    let e = gamecraft_project::inspect(&bytes, &|_: &str| None).unwrap_err();
    assert!(e.contains("KHR_draco_mesh_compression"), "{e}");
    // Required, and read: no problem.
    let mut g = model(
        "Body",
        "Box",
        plain(),
        json!({}),
        None,
        json!({"mimeType": "image/png"}),
    );
    g.doc["extensionsUsed"] = json!(["KHR_texture_transform"]);
    g.doc["extensionsRequired"] = json!(["KHR_texture_transform"]);
    let r = check(&g.bytes());
    assert_eq!(r.verdict, Verdict::Ok, "{}", problems(&r));
}

/// A mesh in a compression the engine cannot decode is refused, naming the mesh and the
/// compression, whether or not the file requires the extension.
#[test]
fn a_mesh_in_a_compression_is_refused_naming_the_mesh() {
    for required in [false, true] {
        let mut g = model(
            "Body",
            "Box",
            plain(),
            json!({"extensions": {"KHR_draco_mesh_compression": {"bufferView": 0, "attributes": {"POSITION": 0}}}}),
            None,
            json!({"mimeType": "image/png"}),
        );
        g.doc["extensionsUsed"] = json!(["KHR_draco_mesh_compression"]);
        if required {
            g.doc["extensionsRequired"] = json!(["KHR_draco_mesh_compression"]);
        }
        let r = check(&g.bytes());
        assert_eq!(r.verdict, Verdict::Refused, "required {required}");
        let said = problems(&r);
        if required {
            // Required comes first: the whole file is one the engine cannot draw.
            assert!(
                said.contains("requires the extension `KHR_draco_mesh_compression`"),
                "{said}"
            );
        } else {
            assert!(
                said.contains("mesh `Body` is in `KHR_draco_mesh_compression`")
                    && said.contains("export the model without compression"),
                "{said}"
            );
        }
    }
    // Another extension on the primitive, one that loses nothing, is left out with a sentence.
    let mut g = model(
        "Body",
        "Box",
        plain(),
        json!({"extensions": {"X_nothing": {}}}),
        None,
        json!({"mimeType": "image/png"}),
    );
    g.doc["extensionsUsed"] = json!(["X_nothing"]);
    let r = check(&g.bytes());
    assert_eq!(r.verdict, Verdict::DrawnWithProblems, "{}", problems(&r));
    assert!(problems(&r).contains("`X_nothing`"), "{}", problems(&r));
}

/// An image as a `data:` URI: the renderer refuses it (a host hands it files), and so does
/// `model.check`, with the same reason. Importing the file into a pack takes the image into
/// the texture store instead (`textures.rs`).
#[test]
fn an_image_as_a_data_uri_is_refused_as_the_renderer_refuses_it() {
    let png = wood();
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "Box", "mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "material": 0}]}],
        "materials": [{"name": "wall", "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}}],
        "textures": [{"source": 0}],
        "images": [{"uri": format!("data:image/png;base64,{}", base64(&png))}],
        "buffers": [{"byteLength": 8}],
        "bufferViews": [{"buffer": 0, "byteLength": 8}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 2, "type": "VEC3",
                       "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 0.0]}],
    });
    let r = check(&serde_json::to_vec(&doc).unwrap());
    assert_eq!(r.verdict, Verdict::Refused, "{r:?}");
    let said = problems(&r);
    assert!(
        said.contains("an image is embedded as a data: URI") && said.contains(".glb"),
        "{said}"
    );
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        let keep = chunk.len() + 1;
        for k in 0..4 {
            if k < keep {
                out.push(TABLE[(n >> (18 - 6 * k)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// An image in a format the engine does not decode is a problem naming the image, its format,
/// the texture and the material that use it; the model is drawn without it.
#[test]
fn an_image_the_engine_does_not_decode_is_a_problem_naming_it() {
    let g = model(
        "Body",
        "Box",
        material(
            "wall",
            &[
                ("base_color", json!({"index": 0})),
                ("normal", json!({"index": 0})),
            ],
        ),
        json!({}),
        None,
        json!({"mimeType": "image/webp"}),
    );
    let r = check(&g.bytes());
    assert_eq!(r.verdict, Verdict::DrawnWithProblems, "{r:?}");
    let said = problems(&r);
    assert!(
        said.contains("image 0")
            && said.contains("the `base_color` texture of material `wall` and the `normal` texture of material `wall`")
            && said.contains("a WebP image")
            && said.contains("PNG and JPEG"),
        "{said}"
    );
    // By its file name, and KTX2.
    for (uri, format) in [("tex/albedo.ktx2", "KTX2"), ("tex/albedo.webp", "WebP")] {
        let mut g = model("Body", "Box", plain(), json!({}), None, json!({"uri": uri}));
        g.doc["bufferViews"].as_array_mut().unwrap().pop();
        g.doc["images"] = json!([{"uri": uri}]);
        let r = check(&g.bytes());
        assert!(
            problems(&r).contains(&format!("a {format} image")),
            "{uri}: {:?}",
            r.problems
        );
    }
}

/// A texture transform every texture of a material shares is applied to the texture
/// coordinates and shown; nothing is left out.
#[test]
fn a_texture_transform_every_texture_shares_is_applied_and_shown() {
    let transform = json!({"offset": [0.5, 0.0], "rotation": 0.5, "scale": [4.0, 2.0]});
    let m = material(
        "wall",
        &[
            (
                "base_color",
                json!({"index": 0, "extensions": {"KHR_texture_transform": transform}}),
            ),
            (
                "normal",
                json!({"index": 0, "extensions": {"KHR_texture_transform": transform}}),
            ),
        ],
    );
    let mut g = model(
        "Body",
        "Box",
        m,
        json!({}),
        None,
        json!({"mimeType": "image/png"}),
    );
    g.doc["extensionsUsed"] = json!(["KHR_texture_transform"]);
    let bytes = g.bytes();
    let r = check(&bytes);
    assert_eq!(r.verdict, Verdict::Ok, "{}", problems(&r));
    assert!(r.problems.is_empty(), "{r:?}");
    // Its normal map's tangents are the one thing worth knowing.
    assert_eq!(r.notes.len(), 1, "{r:?}");
    assert!(
        r.notes[0].contains("normal map of material `wall`"),
        "{r:?}"
    );
    assert_eq!(r.extensions.approximated, ["KHR_texture_transform"]);
    assert!(r.extensions.read.is_empty() && r.extensions.left_out.is_empty());
    assert!(!r.materials[0].glass);
    assert_eq!(
        r.materials[0].texture_transform,
        Some(UvTransform {
            offset: [0.5, 0.0],
            rotation: 0.5,
            scale: [4.0, 2.0]
        })
    );
    let s = gamecraft_project::inspect(&bytes, &|_: &str| None).unwrap();
    assert_eq!(
        s.features.uv_transforms,
        vec![r.materials[0].texture_transform]
    );
    // The extension's own texture coordinate set is read where it is 0 too.
    let m = material(
        "wall",
        &[(
            "base_color",
            json!({"index": 0, "extensions": {"KHR_texture_transform": {"texCoord": 0, "scale": [2.0, 2.0]}}}),
        )],
    );
    let mut g = model(
        "Body",
        "Box",
        m,
        json!({}),
        None,
        json!({"mimeType": "image/png"}),
    );
    g.doc["extensionsUsed"] = json!(["KHR_texture_transform"]);
    let r = check(&g.bytes());
    assert_eq!(r.verdict, Verdict::Ok, "{}", problems(&r));
    assert_eq!(
        r.materials[0].texture_transform.map(|t| t.scale),
        Some([2.0, 2.0])
    );
}

/// One texture coordinate set per vertex: a texture with a transform of its own takes the one
/// every texture shares, else that of the base colour texture, and it is said.
#[test]
fn a_texture_transform_of_its_own_is_replaced_and_said() {
    // Tiled base colour, a normal map that is not: both take the base colour's transform.
    let m = material(
        "wall",
        &[
            (
                "base_color",
                json!({"index": 0, "extensions": {"KHR_texture_transform": {"scale": [4.0, 4.0]}}}),
            ),
            ("normal", json!({"index": 0})),
        ],
    );
    let mut g = model(
        "Body",
        "Box",
        m,
        json!({}),
        None,
        json!({"mimeType": "image/png"}),
    );
    g.doc["extensionsUsed"] = json!(["KHR_texture_transform"]);
    let bytes = g.bytes();
    let r = check(&bytes);
    assert_eq!(r.verdict, Verdict::DrawnWithProblems, "{r:?}");
    assert_eq!(
        r.materials[0].texture_transform.map(|t| t.scale),
        Some([4.0, 4.0])
    );
    let said = problems(&r);
    assert!(
        said.contains(&format!(
            "{FILE}: the `normal` texture of material `wall` is mapped with the transform of its \
             `base_color` texture (scale [4, 4]) instead of its own (none)"
        )),
        "{said}"
    );
    assert_eq!(r.problems.len(), 1, "{r:?}");
    // A normal map of its own transform, a base colour that has none: none is applied.
    let m = material(
        "wall",
        &[
            ("base_color", json!({"index": 0})),
            (
                "normal",
                json!({"index": 0, "extensions": {"KHR_texture_transform": {"scale": [2.0, 2.0]}}}),
            ),
        ],
    );
    let mut g = model(
        "Body",
        "Box",
        m,
        json!({}),
        None,
        json!({"mimeType": "image/png"}),
    );
    g.doc["extensionsUsed"] = json!(["KHR_texture_transform"]);
    let bytes = g.bytes();
    let r = check(&bytes);
    assert_eq!(r.materials[0].texture_transform, None);
    assert!(
        problems(&r).contains("instead of its own (scale [2, 2])"),
        "{}",
        problems(&r)
    );
    // No base colour texture: the first texture's transform is the one every texture takes.
    let m = material(
        "wall",
        &[
            (
                "metallic_roughness",
                json!({"index": 0, "extensions": {"KHR_texture_transform": {"offset": [0.25, 0.75]}}}),
            ),
            (
                "occlusion",
                json!({"index": 0, "extensions": {"KHR_texture_transform": {"offset": [0.25, 0.75], "rotation": 1.0}}}),
            ),
        ],
    );
    let mut g = model(
        "Body",
        "Box",
        m,
        json!({}),
        None,
        json!({"mimeType": "image/png"}),
    );
    g.doc["extensionsUsed"] = json!(["KHR_texture_transform"]);
    let r = check(&g.bytes());
    assert_eq!(
        r.materials[0].texture_transform.map(|t| t.offset),
        Some([0.25, 0.75])
    );
    assert!(
        problems(&r).contains("mapped with the transform of its `metallic_roughness` texture"),
        "{}",
        problems(&r)
    );
}

/// A texture on another texture coordinate set than the first is mapped with the first, said.
#[test]
fn a_texture_on_another_texture_coordinate_set_is_said() {
    let m = material(
        "wall",
        &[("base_color", json!({"index": 0, "texCoord": 1}))],
    );
    let mut g = model(
        "Body",
        "Box",
        m,
        json!({}),
        None,
        json!({"mimeType": "image/png"}),
    );
    g.doc["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_1"] = json!(2);
    let r = check(&g.bytes());
    assert_eq!(r.verdict, Verdict::DrawnWithProblems, "{r:?}");
    assert!(
        problems(&r).contains(
            "the `base_color` texture of material `wall` uses `TEXCOORD_1`, which the engine \
             does not read: it is mapped with `TEXCOORD_0`"
        ),
        "{}",
        problems(&r)
    );
    // The set a texture transform names overrides the texture's own.
    let m = material(
        "wall",
        &[(
            "base_color",
            json!({"index": 0, "extensions": {"KHR_texture_transform": {"texCoord": 2}}}),
        )],
    );
    let mut g = model(
        "Body",
        "Box",
        m,
        json!({}),
        None,
        json!({"mimeType": "image/png"}),
    );
    g.doc["extensionsUsed"] = json!(["KHR_texture_transform"]);
    let r = check(&g.bytes());
    assert!(problems(&r).contains("`TEXCOORD_2`"), "{}", problems(&r));
}

/// A file that requires the extension opens (the `gltf` crate knows it) and is drawn with its
/// transform: `ok`.
#[test]
fn a_required_texture_transform_opens() {
    let m = material(
        "wall",
        &[(
            "base_color",
            json!({"index": 0, "extensions": {"KHR_texture_transform": {"scale": [4.0, 4.0]}}}),
        )],
    );
    let mut g = model(
        "Body",
        "Box",
        m,
        json!({}),
        None,
        json!({"mimeType": "image/png"}),
    );
    g.doc["extensionsUsed"] = json!(["KHR_texture_transform"]);
    g.doc["extensionsRequired"] = json!(["KHR_texture_transform"]);
    let r = check(&g.bytes());
    assert_eq!(r.verdict, Verdict::Ok, "{}", problems(&r));
    assert_eq!(
        r.materials[0].texture_transform.map(|t| t.scale),
        Some([4.0, 4.0])
    );
    assert_eq!(r.extensions.required, ["KHR_texture_transform"]);
}

/// A transform that is not well formed is left out, said; the default is not. On a slot the
/// `gltf` crate types itself (the base colour) the file is not glTF and is refused as such.
#[test]
fn a_texture_transform_that_is_not_well_formed_is_left_out_and_said() {
    for (transform, field) in [
        (json!({"scale": "big"}), "`scale` is not a pair of numbers"),
        (
            json!({"offset": [0.5]}),
            "`offset` is not a pair of numbers",
        ),
        (
            json!({"rotation": [1.0]}),
            "`rotation` is not a finite number",
        ),
        (
            json!({"scale": [1.0, 1e40]}),
            "`scale` is not a pair of finite numbers",
        ),
    ] {
        let m = material(
            "wall",
            &[(
                "normal",
                json!({"index": 0, "extensions": {"KHR_texture_transform": transform}}),
            )],
        );
        let mut g = model(
            "Body",
            "Box",
            m,
            json!({}),
            None,
            json!({"mimeType": "image/png"}),
        );
        g.doc["extensionsUsed"] = json!(["KHR_texture_transform"]);
        let r = check(&g.bytes());
        assert_eq!(r.verdict, Verdict::DrawnWithProblems, "{r:?}");
        assert!(r.materials[0].texture_transform.is_none(), "{r:?}");
        let said = problems(&r);
        assert!(
            said.contains("the `KHR_texture_transform` of the `normal` texture of material `wall` is not well formed")
                && said.contains(field),
            "{said}"
        );
    }
    let m = material(
        "wall",
        &[(
            "base_color",
            json!({"index": 0, "extensions": {"KHR_texture_transform": {"scale": "big"}}}),
        )],
    );
    let mut g = model(
        "Body",
        "Box",
        m,
        json!({}),
        None,
        json!({"mimeType": "image/png"}),
    );
    g.doc["extensionsUsed"] = json!(["KHR_texture_transform"]);
    let r = check(&g.bytes());
    assert_eq!(r.verdict, Verdict::Refused, "{r:?}");
    assert!(
        problems(&r).contains("not a glTF model"),
        "{}",
        problems(&r)
    );
}

/// An emissive texture is read (it multiplies the emissive factor and strength, since
/// 2026-12-06): nothing is left out, the verdict is `ok`, and the material's `emissive` texture
/// is reported.
#[test]
fn an_emissive_texture_is_read_and_nothing_is_left_out() {
    let mut m = material(
        "lamp",
        &[
            ("emissive", json!({"index": 0})),
            ("base_color", json!({"index": 0})),
        ],
    );
    m["emissiveFactor"] = json!([0.5, 0.1, 0.0]);
    m["extensions"] = json!({"KHR_materials_emissive_strength": {"emissiveStrength": 3.0}});
    let mut g = model(
        "Body",
        "Box",
        m,
        json!({}),
        None,
        json!({"mimeType": "image/png"}),
    );
    g.doc["extensionsUsed"] = json!(["KHR_materials_emissive_strength"]);
    let bytes = g.bytes();
    let r = check(&bytes);
    assert_eq!(r.verdict, Verdict::Ok, "{r:?}");
    assert_eq!(r.extensions.read, ["KHR_materials_emissive_strength"]);
    assert!(r.problems.is_empty() && r.notes.is_empty(), "{r:?}");
    assert_eq!(r.materials[0].textures["emissive"], "image 0");
    // Nor does `asset.list` warn.
    let summary = gamecraft_project::inspect(&bytes, &|_: &str| None).unwrap();
    assert!(summary.warnings().is_empty(), "{:?}", summary.warnings());
    // A factor of black (glTF's default where a file leaves it out) shows none of the texture:
    // said, as information, so nobody waits for a glow that cannot come.
    let mut m = material("lamp", &[("emissive", json!({"index": 0}))]);
    let g = model(
        "Body",
        "Box",
        m.clone(),
        json!({}),
        None,
        json!({"mimeType": "image/png"}),
    );
    let r = check(&g.bytes());
    assert_eq!(r.verdict, Verdict::Ok, "{r:?}");
    assert_eq!(
        r.notes,
        [format!(
            "{FILE}: material `lamp` has an emissive texture and an emissive factor of black \
             (glTF's default where the file leaves it out): nothing glows; set an emissive \
             factor of 1 to show the texture"
        )],
        "{r:?}"
    );
    // Glass still takes one tint and does not glow: its emissive texture is left out, said.
    m["name"] = json!("lamp_glass");
    let g = model(
        "Body",
        "Box",
        m,
        json!({}),
        None,
        json!({"mimeType": "image/png"}),
    );
    let r = check(&g.bytes());
    assert_eq!(r.verdict, Verdict::DrawnWithProblems, "{r:?}");
    assert!(
        problems(&r).contains(
            "material `lamp_glass` is glass: the renderer's glass takes one tint and does not \
             glow, so its textures and its glow are left out"
        ),
        "{}",
        problems(&r)
    );
}

/// A transmissive material is thin glass of its factor (said), its transmission texture is not
/// read (said), and glass takes one tint and does not glow.
#[test]
fn a_transmissive_material_is_thin_glass_and_its_texture_is_left_out() {
    let mut window = material("window", &[]);
    window["extensions"] = json!({"KHR_materials_transmission": {
        "transmissionFactor": 0.8, "transmissionTexture": {"index": 0}}});
    let mut bottle = material("bottle_glass", &[("base_color", json!({"index": 0}))]);
    bottle["emissiveFactor"] = json!([1.0, 0.0, 0.0]);
    bottle["alphaMode"] = json!("MASK");
    let mut g = model(
        "Body",
        "Box",
        window,
        json!({}),
        None,
        json!({"mimeType": "image/png"}),
    );
    g.doc["materials"] = json!([g.doc["materials"][0], bottle]);
    g.doc["extensionsUsed"] = json!(["KHR_materials_transmission"]);
    let bytes = g.bytes();
    let r = check(&bytes);
    assert_eq!(r.verdict, Verdict::DrawnWithProblems, "{r:?}");
    assert_eq!(r.extensions.approximated, ["KHR_materials_transmission"]);
    assert_eq!(r.materials[0].transmission, Some(0.8));
    assert!(r.materials[0].glass);
    assert_eq!(r.materials[1].transmission, None);
    assert!(r.materials[1].glass, "named like glass");
    assert_eq!(
        r.notes,
        [format!(
            "{FILE}: material `window` is transmissive (0.8): it is drawn as the renderer's \
             thin glass, its base colour the tint and its opacity what is not transmitted (0.2)"
        )],
        "{r:?}"
    );
    let said = problems(&r);
    assert!(
        said.contains(&format!(
            "{FILE}: material `window` has a transmission texture, which the engine does not \
             read: the whole material is glass of its transmission factor (0.8)"
        )),
        "{said}"
    );
    assert!(
        said.contains(&format!(
            "{FILE}: material `bottle_glass` is glass: the renderer's glass takes one tint and \
             does not glow, so its textures and its glow are left out"
        )),
        "{said}"
    );
    assert!(
        said.contains("is glass with an alpha mask, which the engine leaves out"),
        "{said}"
    );
    let s = gamecraft_project::inspect(&bytes, &|_: &str| None).unwrap();
    assert_eq!(s.features.transmission, [0.8, 0.0]);
    assert_eq!(s.warnings().len(), 3, "{:?}", s.warnings());
    // Glass with textures and no glow: one thing left out, its own verb.
    let mut textured = material("window", &[("base_color", json!({"index": 0}))]);
    textured["extensions"] = json!({"KHR_materials_transmission": {"transmissionFactor": 0.5}});
    let r = check(
        &model(
            "Body",
            "Box",
            textured,
            json!({}),
            None,
            json!({"mimeType": "image/png"}),
        )
        .bytes(),
    );
    assert!(
        problems(&r).contains("does not glow, so its textures are left out"),
        "{}",
        problems(&r)
    );
    // A factor of 0 transmits nothing: no glass, nothing said.
    let mut off = material("pane", &[]);
    off["extensions"] = json!({"KHR_materials_transmission": {"transmissionFactor": 0.0}});
    let mut g = model(
        "Body",
        "Box",
        off,
        json!({}),
        None,
        json!({"mimeType": "image/png"}),
    );
    g.doc["extensionsUsed"] = json!(["KHR_materials_transmission"]);
    let r = check(&g.bytes());
    assert_eq!(r.verdict, Verdict::Ok, "{r:?}");
    assert!(!r.materials[0].glass && r.materials[0].transmission.is_none());
}

/// The file's `TANGENT` is read where a mesh carries a whole set (since 2026-12-06: its normal
/// map is shaded in the frame it gives) and not where it has none (the frame is built per
/// pixel): reported per normal-mapped material (`tangents`) and said once in `notes`. A
/// `TANGENT` the engine cannot read is said with its reason.
#[test]
fn the_file_s_tangents_are_reported_read_or_left_to_the_shader_s_frame() {
    let m = material("wall", &[("normal", json!({"index": 0}))]);
    // Without TANGENT: the frame is built per pixel, said.
    let r = check(
        &model(
            "Body",
            "Box",
            m.clone(),
            json!({}),
            None,
            json!({"mimeType": "image/png"}),
        )
        .bytes(),
    );
    assert_eq!(r.verdict, Verdict::Ok, "{}", problems(&r));
    assert_eq!(
        r.notes,
        [format!(
            "{FILE}: the normal map of material `wall` is shaded in a frame built per pixel \
             from screen-space derivatives: `Body` has no `TANGENT`"
        )],
        "{r:?}"
    );
    assert_eq!(
        r.materials[0].tangents,
        Some(Tangents {
            file: vec![],
            derivatives: vec!["Body".to_string()]
        }),
        "{r:?}"
    );
    // With a well formed TANGENT: read, and said.
    let r = check(
        &model(
            "Body",
            "Box",
            m.clone(),
            json!({}),
            Some(36),
            json!({"mimeType": "image/png"}),
        )
        .bytes(),
    );
    assert_eq!(r.verdict, Verdict::Ok, "{}", problems(&r));
    assert_eq!(
        r.notes,
        [format!(
            "{FILE}: the normal map of material `wall` is shaded in the frame of the file's \
             `TANGENT` (`Body`)"
        )],
        "{r:?}"
    );
    assert_eq!(
        r.materials[0].tangents,
        Some(Tangents {
            file: vec!["Body".to_string()],
            derivatives: vec![]
        }),
        "{r:?}"
    );
    // A material without a normal map reports no tangents: they would shade nothing.
    let plain = check(
        &model(
            "Body",
            "Box",
            material("plain", &[("base_color", json!({"index": 0}))]),
            json!({}),
            Some(36),
            json!({"mimeType": "image/png"}),
        )
        .bytes(),
    );
    assert_eq!(plain.materials[0].tangents, None, "{plain:?}");
    assert!(plain.notes.is_empty(), "{plain:?}");
    // One the engine cannot read (empty): said with the reason, as a frame built per pixel.
    let r = check(
        &model(
            "Body",
            "Box",
            m.clone(),
            json!({}),
            Some(0),
            json!({"mimeType": "image/png"}),
        )
        .bytes(),
    );
    assert_eq!(r.verdict, Verdict::Ok, "{r:?}");
    assert!(
        notes(&r).contains(
            "mesh `Body`: the TANGENT accessor 3 is empty; the `TANGENT` is not read, and its \
             normal map is shaded in a frame built per pixel from screen-space derivatives"
        ),
        "{r:?}"
    );
    assert_eq!(
        r.materials[0].tangents,
        Some(Tangents {
            file: vec![],
            derivatives: vec!["Body".to_string()]
        }),
        "{r:?}"
    );
    // Too short for the primitive's vertices: not read either, said with its counts.
    let r = check(
        &model(
            "Body",
            "Box",
            m,
            json!({}),
            Some(4),
            json!({"mimeType": "image/png"}),
        )
        .bytes(),
    );
    assert!(
        notes(&r).contains(
            "mesh `Body`: the TANGENT accessor 3 has 4 values for 36 vertices; the `TANGENT` \
             is not read"
        ),
        "{r:?}"
    );
}

/// Morph targets are not played, a primitive that is no triangle list is not drawn: said.
#[test]
fn morph_targets_and_undrawn_primitives_are_problems() {
    let mut g = model(
        "Body",
        "Box",
        plain(),
        json!({"targets": [{}]}),
        None,
        json!({"mimeType": "image/png"}),
    );
    // A second mesh of lines.
    let points = f32s(&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    let position = g.accessor(
        F32,
        "VEC3",
        2,
        &points,
        json!({"min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 1.0]}),
    );
    let meshes = g.doc["meshes"].as_array().unwrap().len();
    g.doc["meshes"].as_array_mut().unwrap().push(json!({
        "name": "Wire", "primitives": [{"attributes": {"POSITION": position}, "mode": 1}]}));
    g.doc["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "Wire", "mesh": meshes}));
    g.doc["scenes"][0]["nodes"] = json!([0, 1]);
    let r = check(&g.bytes());
    assert_eq!(r.verdict, Verdict::DrawnWithProblems, "{r:?}");
    assert_eq!(
        r.problems,
        [
            format!("{FILE}: mesh `Body` has morph targets, which the engine does not play"),
            format!(
                "{FILE}: mesh `Wire` has a primitive drawn as lines, which the engine does not \
                 draw (triangles, strips and fans are)"
            ),
        ],
        "{r:?}"
    );
}

/// An extension the engine does not read is left out by name, a problem; what it loses is said.
#[test]
fn extensions_left_out_are_named_with_what_they_lose() {
    let mut g = model(
        "Body",
        "Box",
        plain(),
        json!({}),
        None,
        json!({"mimeType": "image/png"}),
    );
    g.doc["extensionsUsed"] = json!([
        "KHR_materials_unlit",
        "KHR_lights_punctual",
        "X_mine",
        "KHR_materials_unlit"
    ]);
    let r = check(&g.bytes());
    assert_eq!(r.verdict, Verdict::DrawnWithProblems, "{r:?}");
    assert_eq!(
        r.extensions.left_out,
        ["KHR_materials_unlit", "KHR_lights_punctual", "X_mine"]
    );
    assert_eq!(r.problems.len(), 3, "{r:?}");
    assert!(
        problems(&r).contains("an unlit material is drawn as a lit one"),
        "{}",
        problems(&r)
    );
    assert!(
        problems(&r).contains("its lights are not drawn (a `light` component lights)"),
        "{}",
        problems(&r)
    );
    assert!(
        problems(&r).contains(
            "`X_mine`, which the engine does not read: what it adds is left out of the picture"
        ),
        "{}",
        problems(&r)
    );
}

/// What the engine does with a model's glTF features is among `asset.list`'s `warnings`
/// ([`gamecraft_project::ModelSummary::warnings`]): a transmission texture, which is not read.
#[test]
fn the_summary_s_warnings_hold_what_is_left_out() {
    let mut m = material("wall", &[]);
    m["extensions"] = json!({"KHR_materials_transmission": {
        "transmissionFactor": 0.5, "transmissionTexture": {"index": 0}}});
    let bytes = model(
        "Body",
        "Box",
        m,
        json!({}),
        None,
        json!({"mimeType": "image/png"}),
    )
    .bytes();
    let s = gamecraft_project::inspect(&bytes, &|_: &str| None).unwrap();
    assert_eq!(
        s.warnings(),
        [
            "material `wall` has a transmission texture, which the engine does not read: the \
          whole material is glass of its transmission factor (0.5)"
                .to_string()
        ]
    );
}

#[test]
fn image_formats_are_read_from_bytes_mime_types_and_names() {
    use features::ImageFormat as F;
    assert_eq!(
        features::image_format(Some(b"\x89PNG\r\n\x1a\nxx"), None, None),
        Some(F::Png)
    );
    assert_eq!(
        features::image_format(Some(b"\xff\xd8\xffxx"), None, None),
        Some(F::Jpeg)
    );
    assert_eq!(
        features::image_format(Some(b"RIFF\0\0\0\0WEBPxx"), None, None),
        Some(F::WebP)
    );
    assert_eq!(
        features::image_format(Some(b"\xabKTX 20\xbb\r\n\x1a\n"), None, None),
        Some(F::Ktx2)
    );
    assert_eq!(
        features::image_format(Some(b"????????????"), None, None),
        Some(F::Other)
    );
    assert_eq!(features::image_format(Some(b"??"), None, None), None);
    assert_eq!(
        features::image_format(None, Some("image/webp"), None),
        Some(F::WebP)
    );
    assert_eq!(
        features::image_format(None, None, Some("tex/A.JPG")),
        Some(F::Jpeg)
    );
    assert_eq!(
        features::image_format(None, None, Some("data:image/ktx2;base64,AA")),
        Some(F::Ktx2)
    );
    assert_eq!(features::image_format(None, None, Some("tex/albedo")), None);
    assert!(!F::WebP.decoded() && F::Png.decoded());
    assert!(
        features::is_glass("Window Glass")
            && features::is_glass("glass")
            && !features::is_glass("wall")
    );
}

#[test]
fn the_texture_transform_is_the_extension_s_affine_map() {
    let t = UvTransform {
        offset: [0.5, 0.0],
        rotation: 0.0,
        scale: [4.0, 2.0],
    };
    assert_eq!(t.apply([1.0, 1.0], t.sin_cos()), [4.5, 2.0]);
    assert!(!t.is_identity() && UvTransform::IDENTITY.is_identity());
    // A quarter turn: (1, 0) goes to (0, 1) before the offset and the scale.
    let t = UvTransform {
        offset: [0.0, 0.0],
        rotation: std::f32::consts::FRAC_PI_2,
        scale: [1.0, 1.0],
    };
    let [u, v] = t.apply([1.0, 0.0], t.sin_cos());
    assert!((u - 0.0).abs() < 1e-6 && (v - 1.0).abs() < 1e-6, "{u} {v}");
    // Scale, then turn, then offset: the GLSL of the extension.
    let t = UvTransform {
        offset: [1.0, 2.0],
        rotation: std::f32::consts::FRAC_PI_2,
        scale: [2.0, 3.0],
    };
    // (2, 3) turned a quarter turn is (-3, 2); the offset makes it (-2, 4).
    let [u, v] = t.apply([1.0, 1.0], t.sin_cos());
    assert!((u + 2.0).abs() < 1e-6 && (v - 4.0).abs() < 1e-6, "{u} {v}");
}
