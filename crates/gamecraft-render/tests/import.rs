//! What a glTF file may assume, at the renderer (`design/projects.md`): the conventions (Y up,
//! metres, -Z forward, nothing converted) hold for the vertices the renderer uploads; a
//! texture transform (`KHR_texture_transform`) is applied to the texture coordinates; a
//! transmission (`KHR_materials_transmission`) is read as thin glass; a material's emissive
//! texture is the material's emissive map and a primitive's `TANGENT` is the frame of its
//! normal map (both since 2026-12-06); and a file the engine cannot draw is refused with its
//! reason. The same read from the pixels of pictures on a real GPU (skips without an adapter,
//! fails with `GAMECRAFT_REQUIRE_GPU=1`): a texture tiled by its transform beside the same
//! texture plain, a glow through its emissive texture (lit where it is bright, dark where it
//! is black), a pane clear where an opaque one hides what is behind it, and a normal-mapped
//! quad that draws the same with the file's tangents as without them, and another picture
//! with tangents turned. The models and their textures are built in the test.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::model::{TexRef, parse};
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::{Component, EntityDraft, World};
use serde_json::{Value, json};
use std::sync::{Mutex, MutexGuard, OnceLock};

#[allow(dead_code)]
#[path = "common/glb.rs"]
mod glb;

/// A GLB under construction.
struct Glb {
    doc: Value,
    bin: Vec<u8>,
}

impl Glb {
    fn new() -> Glb {
        Glb {
            doc: json!({
                "asset": {"version": "2.0"},
                "scene": 0,
                "scenes": [{"nodes": []}],
                "nodes": [],
                "meshes": [],
                "materials": [],
                "accessors": [],
                "bufferViews": [],
                "buffers": [{"byteLength": 0}],
            }),
            bin: Vec::new(),
        }
    }

    /// A node without a mesh, named `name`, `at` metres from the scene's origin. Its index.
    fn node(&mut self, name: &str, at: [f32; 3]) -> usize {
        let index = self.doc["nodes"].as_array().unwrap().len();
        self.doc["nodes"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name": name, "translation": at}));
        self.doc["scenes"][0]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(json!(index));
        index
    }

    /// Appends the box `lo`..`hi` as the mesh named `name`, of material `material`, with the
    /// texture coordinates 0..1 on every face (u to the right seen from outside, v up), and
    /// the node that draws it: under the node `parent`, `at` metres from it, or in the scene
    /// at the origin. The node's index.
    fn cuboid(
        &mut self,
        name: &str,
        lo: [f32; 3],
        hi: [f32; 3],
        material: usize,
        parent: Option<(usize, [f32; 3])>,
    ) -> usize {
        let (mut positions, mut normals, mut uvs) = (Vec::new(), Vec::new(), Vec::new());
        for axis in 0..3 {
            for sign in [0.0f32, 1.0] {
                let (a, b) = match axis {
                    0 => (1, 2),
                    1 => (2, 0),
                    _ => (0, 1),
                };
                let corner = |u: f32, v: f32| {
                    let mut p = lo;
                    p[axis] = if sign == 0.0 { lo[axis] } else { hi[axis] };
                    p[a] = if u == 0.0 { lo[a] } else { hi[a] };
                    p[b] = if v == 0.0 { lo[b] } else { hi[b] };
                    p
                };
                let c = [
                    corner(0.0, 0.0),
                    corner(1.0, 0.0),
                    corner(1.0, 1.0),
                    corner(0.0, 1.0),
                ];
                let t: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
                // Counter-clockwise from outside: u cross v is the axis, so the positive
                // faces take the corners in order and the negative ones the other way.
                let triangles: [(usize, usize, usize); 2] = if sign == 1.0 {
                    [(0, 1, 2), (0, 2, 3)]
                } else {
                    [(0, 2, 1), (0, 3, 2)]
                };
                for tri in triangles {
                    for k in [tri.0, tri.1, tri.2] {
                        positions.extend_from_slice(&c[k]);
                        uvs.extend_from_slice(&t[k]);
                        let mut n = [0.0; 3];
                        n[axis] = if sign == 0.0 { -1.0 } else { 1.0 };
                        normals.extend_from_slice(&n);
                    }
                }
            }
        }
        let position = glb::accessor(&mut self.doc, &mut self.bin, "VEC3", 36, &positions);
        let normal = glb::accessor(&mut self.doc, &mut self.bin, "VEC3", 36, &normals);
        let uv = glb::accessor(&mut self.doc, &mut self.bin, "VEC2", 36, &uvs);
        let mesh = self.doc["meshes"].as_array().unwrap().len();
        self.doc["meshes"].as_array_mut().unwrap().push(json!({
            "name": name,
            "primitives": [{
                "attributes": {"POSITION": position, "NORMAL": normal, "TEXCOORD_0": uv},
                "material": material,
            }]
        }));
        let node = self.doc["nodes"].as_array().unwrap().len();
        self.doc["nodes"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name": name, "mesh": mesh}));
        match parent {
            Some((parent, at)) => {
                self.doc["nodes"][node]["translation"] = json!(at);
                let parent_node = &mut self.doc["nodes"][parent];
                if !parent_node.get("children").is_some_and(Value::is_array) {
                    parent_node["children"] = json!([]);
                }
                parent_node["children"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!(node));
            }
            None => self.doc["scenes"][0]["nodes"]
                .as_array_mut()
                .unwrap()
                .push(json!(node)),
        }
        node
    }

    /// Appends a quad standing upright at `at` (its bottom-left corner), `width` by `height`
    /// metres, facing +z (the camera of [`CAMERA`]), of material `material`, and the node that
    /// draws it in the scene; the node's index. Its texture coordinates are 0..1 with u to the
    /// right and v down from the top (glTF's origin), so a texture stands as in an image
    /// viewer. `tangents`, when given, is the file's `TANGENT` of each of its vertices.
    #[allow(clippy::too_many_arguments)]
    fn quad(
        &mut self,
        name: &str,
        at: [f32; 3],
        width: f32,
        height: f32,
        material: usize,
        tangents: Option<[f32; 4]>,
    ) -> usize {
        let [x, y, z] = at;
        let corners = [
            [x, y, z],
            [x + width, y, z],
            [x + width, y + height, z],
            [x, y + height, z],
        ];
        let uv_of = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
        // Counter-clockwise seen from +z.
        let mut positions = Vec::new();
        let mut uvs = Vec::new();
        let mut normals = Vec::new();
        for k in [0, 1, 2, 0, 2, 3] {
            positions.extend_from_slice(&corners[k]);
            uvs.extend_from_slice(&uv_of[k]);
            normals.extend_from_slice(&[0.0, 0.0, 1.0]);
        }
        let position = glb::accessor(&mut self.doc, &mut self.bin, "VEC3", 6, &positions);
        let normal = glb::accessor(&mut self.doc, &mut self.bin, "VEC3", 6, &normals);
        let uv = glb::accessor(&mut self.doc, &mut self.bin, "VEC2", 6, &uvs);
        let mut attributes = json!({"POSITION": position, "NORMAL": normal, "TEXCOORD_0": uv});
        if let Some(t) = tangents {
            let values: Vec<f32> = (0..6).flat_map(|_| t).collect();
            attributes["TANGENT"] = json!(glb::accessor(
                &mut self.doc,
                &mut self.bin,
                "VEC4",
                6,
                &values
            ));
        }
        let mesh = self.doc["meshes"].as_array().unwrap().len();
        self.doc["meshes"].as_array_mut().unwrap().push(json!({
            "name": name,
            "primitives": [{"attributes": attributes, "material": material}]
        }));
        let node = self.doc["nodes"].as_array().unwrap().len();
        self.doc["nodes"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name": name, "mesh": mesh}));
        self.doc["scenes"][0]["nodes"]
            .as_array_mut()
            .unwrap()
            .push(json!(node));
        node
    }

    /// Appends an image (a PNG of `rgba`), and gives its index.
    fn image(&mut self, rgba: &[u8], width: u32, height: u32) -> usize {
        let png = encode_png(rgba, width, height).unwrap();
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let view = self.doc["bufferViews"].as_array().unwrap().len();
        let at = self.bin.len();
        self.doc["bufferViews"].as_array_mut().unwrap().push(json!({
            "buffer": 0, "byteOffset": at, "byteLength": png.len()}));
        self.bin.extend_from_slice(&png);
        if self.doc.get("images").is_none() {
            self.doc["images"] = json!([]);
            self.doc["textures"] = json!([]);
        }
        let index = self.doc["images"].as_array().unwrap().len();
        self.doc["images"]
            .as_array_mut()
            .unwrap()
            .push(json!({"bufferView": view, "mimeType": "image/png"}));
        self.doc["textures"]
            .as_array_mut()
            .unwrap()
            .push(json!({"source": index}));
        index
    }

    /// The bytes of the file.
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

/// A 16 x 16 texture: black on the left half, white on the right half. Wide enough that the
/// filtered edge is a sixteenth of a face, so a quarter of a face is flat colour.
fn columns() -> Vec<u8> {
    let mut rgba = Vec::new();
    for _ in 0..16 {
        for x in 0..16 {
            rgba.extend_from_slice(&if x < 8 { [0, 0, 0, 255] } else { [255; 4] });
        }
    }
    rgba
}

/// A black image of 16 x 16 with a white stripe over its last quarter of columns: far
/// enough from the black for the glare of a glowing stripe not to reach it.
fn stripe() -> Vec<u8> {
    let mut rgba = Vec::new();
    for _ in 0..16 {
        for x in 0..16 {
            rgba.extend_from_slice(&if x < 12 { [0, 0, 0, 255] } else { [255; 4] });
        }
    }
    rgba
}

/// A material named `name` of `base` (RGBA), roughness 0.9, no metal.
fn plain(name: &str, base: [f64; 4]) -> Value {
    json!({
        "name": name,
        "pbrMetallicRoughness": {"baseColorFactor": base, "metallicFactor": 0.0, "roughnessFactor": 0.9},
    })
}

fn none(_: &str) -> Option<Vec<u8>> {
    None
}

fn bounds(data: &gamecraft_render::model::ModelData) -> ([f32; 3], [f32; 3]) {
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for p in &data.prims {
        for v in &p.positions {
            for k in 0..3 {
                lo[k] = lo[k].min(v[k]);
                hi[k] = hi[k].max(v[k]);
            }
        }
    }
    (lo, hi)
}

/// The conventions: a node 1 m up and 1 m forward puts its unit cube 1 m up and 1 m forward of
/// the origin, a metre wide: Y up, metres, -Z forward, nothing converted.
#[test]
fn the_conventions_hold_for_the_vertices_the_renderer_uploads() {
    let mut g = Glb::new();
    g.doc["materials"] = json!([plain("plain", [0.8, 0.8, 0.8, 1.0])]);
    let forward = g.node("Forward", [0.0, 0.0, -1.0]);
    g.cuboid(
        "Up",
        [0.0; 3],
        [1.0; 3],
        0,
        Some((forward, [0.0, 1.0, 0.0])),
    );
    let data = parse(&g.bytes(), &none).unwrap();
    assert_eq!(data.prims.len(), 1);
    let (lo, hi) = bounds(&data);
    assert_eq!(lo, [0.0, 1.0, -1.0], "{lo:?} {hi:?}");
    assert_eq!(hi, [1.0, 2.0, 0.0], "{lo:?} {hi:?}");
}

/// A texture transform is applied to the texture coordinates once: `uv' = offset + R(rotation)
/// (scale * uv)`.
#[test]
fn a_texture_transform_is_applied_to_the_texture_coordinates() {
    type Map = Box<dyn Fn(f32, f32) -> [f32; 2]>;
    let cases: [(Value, Map); 2] = [
        (
            json!({"offset": [0.5, 0.0], "scale": [4.0, 2.0]}),
            Box::new(|u, v| [0.5 + 4.0 * u, 2.0 * v]),
        ),
        (
            json!({"offset": [0.5, 0.0], "rotation": std::f32::consts::FRAC_PI_2, "scale": [4.0, 2.0]}),
            // A quarter turn: (u, v) goes to (-v, u) before the offset and the scale.
            Box::new(|u, v| [0.5 - 2.0 * v, 4.0 * u]),
        ),
    ];
    for (transform, of) in cases {
        let mut g = Glb::new();
        g.image(&columns(), 16, 16);
        let mut m = plain("plain", [1.0; 4]);
        m["pbrMetallicRoughness"]["baseColorTexture"] =
            json!({"index": 0, "extensions": {"KHR_texture_transform": transform}});
        g.doc["materials"] = json!([m]);
        g.doc["extensionsUsed"] = json!(["KHR_texture_transform"]);
        g.cuboid("Box", [0.0; 3], [1.0; 3], 0, None);
        let data = parse(&g.bytes(), &none).unwrap();
        assert!(data.warnings.is_empty(), "{:?}", data.warnings);
        let uvs = &data.prims[0].uvs;
        assert_eq!(uvs.len(), 36);
        for v in [0.0f32, 1.0] {
            for u in [0.0f32, 1.0] {
                let want = of(u, v);
                assert!(
                    uvs.iter()
                        .any(|uv| (uv[0] - want[0]).abs() < 1e-4 && (uv[1] - want[1]).abs() < 1e-4),
                    "uv ({u}, {v}) maps to {want:?}: {uvs:?}"
                );
            }
        }
    }
}

/// A transmission is read (a note of `model.check`, not a warning: nothing is lost that it
/// says); an emissive texture is the material's emissive map and no warning; the factor, the
/// strength and the map are in the data the renderer uploads.
#[test]
fn what_is_read_is_in_the_model_and_nothing_is_left_out() {
    let mut g = Glb::new();
    let columns = g.image(&columns(), 16, 16);
    let mut lamp = plain("lamp", [0.5, 0.5, 0.5, 1.0]);
    lamp["emissiveFactor"] = json!([1.0, 0.05, 0.0]);
    lamp["emissiveTexture"] = json!({"index": columns});
    lamp["extensions"] = json!({"KHR_materials_emissive_strength": {"emissiveStrength": 0.02}});
    let mut pane = plain("pane", [0.1, 0.2, 1.0, 1.0]);
    pane["extensions"] = json!({"KHR_materials_transmission": {"transmissionFactor": 0.9}});
    g.doc["materials"] = json!([lamp, pane]);
    g.doc["extensionsUsed"] = json!([
        "KHR_materials_transmission",
        "KHR_materials_emissive_strength"
    ]);
    g.cuboid("Lamp", [0.0; 3], [1.0; 3], 0, None);
    g.cuboid("Pane", [2.0, 0.0, 0.0], [3.0, 1.0, 1.0], 1, None);
    let data = parse(&g.bytes(), &none).unwrap();
    assert_eq!(data.materials[0].emissive, [1.0, 0.05, 0.0]);
    assert_eq!(data.materials[0].emissive_strength, 0.02);
    assert_eq!(
        data.materials[0].emissive_image,
        Some(TexRef {
            image: columns,
            repeat: true
        }),
        "the emissive texture, repeating as its sampler says (no sampler: repeat)"
    );
    assert_eq!(data.materials[1].emissive_image, None);
    assert_eq!(data.materials[1].transmission, 0.9);
    assert!(!data.materials[1].glass, "not named like glass");
    assert!(data.warnings.is_empty(), "{:?}", data.warnings);
}

/// A file the engine cannot draw is refused with its reason, as every reader refuses it.
#[test]
fn a_file_the_engine_cannot_draw_is_refused_with_its_reason() {
    let mut g = Glb::new();
    g.doc["materials"] = json!([plain("plain", [0.8, 0.8, 0.8, 1.0])]);
    g.cuboid("Box", [0.0; 3], [1.0; 3], 0, None);
    g.doc["extensionsUsed"] = json!(["KHR_draco_mesh_compression"]);
    g.doc["extensionsRequired"] = json!(["KHR_draco_mesh_compression"]);
    let e = parse(&g.bytes(), &none).unwrap_err();
    assert!(
        e.contains("requires the extension `KHR_draco_mesh_compression`")
            && e.contains("export it without it"),
        "{e}"
    );
    // An image as a data: URI: the renderer refuses it, as a host hands it files.
    let mut g = Glb::new();
    g.doc["materials"] = json!([plain("plain", [0.8, 0.8, 0.8, 1.0])]);
    g.cuboid("Box", [0.0; 3], [1.0; 3], 0, None);
    g.doc["images"] = json!([{"uri": "data:image/png;base64,AAAA", "mimeType": "image/png"}]);
    g.doc["textures"] = json!([{"source": 0}]);
    g.doc["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index": 0});
    let json_text = serde_json::to_vec(&g.doc).unwrap();
    let e = parse(&json_text, &none).unwrap_err();
    assert!(e.contains("data: URI"), "{e}");
}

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

/// The camera of `tests/emissive.rs`: 5.5 m in front of the origin, a little above, looking at
/// a point 0.5 m up. A metre on the front of a cube at the origin spans 51 px.
const CAMERA: Camera = Camera {
    position: [0.0, 1.2, 5.5],
    target: [0.0, 0.5, 0.0],
    fov_y_deg: 50.0,
};

/// The picture of `world`, saved under `name` in `out/` (`GAMECRAFT_OUT_DIR`), and the
/// problems its sync reported (what a model's file leaves out is among them, by design).
fn picture(r: &mut WorldRenderer, world: &World, name: &str) -> (Picture, Vec<String>) {
    picture_with(r, world, name, CAMERA, [320, 240])
}

/// [`picture`] from another camera, at another size.
fn picture_with(
    r: &mut WorldRenderer,
    world: &World,
    name: &str,
    camera: Camera,
    [width, height]: [u32; 2],
) -> (Picture, Vec<String>) {
    let problems = r.sync(world, None);
    let p = r
        .render(&PictureRequest {
            width,
            height,
            camera,
            time_s: 0.0,
            exposure: None,
            shadow_filter: None,
        })
        .unwrap();
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out"),
        std::path::PathBuf::from,
    );
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
    (p, problems)
}

/// Mean (r, g, b) of the square of `half * 2 + 1` pixels around (`x`, `y`).
fn mean_around(p: &Picture, x: usize, y: usize, half: usize) -> [f64; 3] {
    let w = p.width as usize;
    let mut sum = [0.0; 3];
    let mut n = 0.0;
    for row in y - half..=y + half {
        for col in x - half..=x + half {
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

/// A world of the entities (name, asset), at noon or at midnight, without terrain.
fn world(entities: &[(&str, &str, f64)], noon: bool) -> World {
    let mut w = World::new("import", 1);
    w.environment.time_of_day_h = if noon { 12.0 } else { 0.0 };
    for (name, asset, x) in entities {
        let component: Component =
            serde_json::from_value(json!({"type": "model", "asset": asset})).unwrap();
        w.add_entity(EntityDraft {
            name: (*name).into(),
            position: [*x, 0.0, 0.0],
            components: vec![component],
            ..EntityDraft::default()
        })
        .unwrap();
    }
    w
}

/// A unit cube standing on the origin, centred on x and z, of material 0: an entity at
/// x = -1.5 shows its front at the columns 57..109 of the picture, one at 1.5 at 211..263.
fn cube_at(g: &mut Glb, name: &str) {
    g.cuboid(name, [-0.5, 0.0, -0.5], [0.5, 1.0, 0.5], 0, None);
}

/// A world of the entities (name, asset), at `hour` of the day, without terrain.
fn world_at(entities: &[(&str, &str, f64)], hour: f64) -> World {
    let mut w = World::new("import", 1);
    w.environment.time_of_day_h = hour;
    for (name, asset, x) in entities {
        let component: Component =
            serde_json::from_value(json!({"type": "model", "asset": asset})).unwrap();
        w.add_entity(EntityDraft {
            name: (*name).into(),
            position: [*x, 0.0, 0.0],
            components: vec![component],
            ..EntityDraft::default()
        })
        .unwrap();
    }
    w
}

/// A tangent-space normal map, 16 x 16, linear: the left half (u < 0.5) leans by `lean` (its x
/// towards +u, its y up the image: the OpenGL convention glTF and the renderer read), the
/// right half flat.
fn normal_map(lean: [f32; 2]) -> Vec<u8> {
    let mut rgba = Vec::new();
    for _ in 0..16 {
        for x in 0..16 {
            let n = if x < 8 {
                let z = (1.0 - lean[0] * lean[0] - lean[1] * lean[1]).sqrt();
                [lean[0], lean[1], z]
            } else {
                [0.0, 0.0, 1.0]
            };
            for c in n {
                rgba.push(((c * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8);
            }
            rgba.push(255);
        }
    }
    rgba
}

/// The rectangle (x0, y0, x1, y1) of the pixels of `p` that differ from `empty` by more than
/// `step` in a channel, four to a side left out: where what `empty`'s world lacks stands
/// (the quad). `None` where nothing does.
fn thing_in(p: &Picture, empty: &Picture, step: u8) -> Option<(usize, usize, usize, usize)> {
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for i in 0..p.rgba.len() / 4 {
        let differs = (0..3).any(|c| p.rgba[i * 4 + c].abs_diff(empty.rgba[i * 4 + c]) > step);
        if differs {
            let (x, y) = (i % p.width as usize, i / p.width as usize);
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
    }
    (x0 + 8 < x1 && y0 + 8 < y1).then_some((x0, y0, x1, y1))
}

/// The mean luma of the pixels of `p` in `rect` (x0, y0, x1, y1), four to a side left out.
fn mean_luma(p: &Picture, rect: (usize, usize, usize, usize)) -> f64 {
    let (x0, y0, x1, y1) = rect;
    let (mut sum, mut n) = (0.0, 0.0);
    for row in y0 + 4..y1 - 4 {
        for col in x0 + 4..x1 - 4 {
            let i = (row * p.width as usize + col) * 4;
            sum += luma([
                f64::from(p.rgba[i]),
                f64::from(p.rgba[i + 1]),
                f64::from(p.rgba[i + 2]),
            ]);
            n += 1.0;
        }
    }
    sum / n
}

/// The mean absolute step, in levels of 255 over all channels, between `a` and `b` over the
/// pixels of `rect`, four to a side left out.
fn mean_step(a: &Picture, b: &Picture, rect: (usize, usize, usize, usize)) -> f64 {
    let (x0, y0, x1, y1) = rect;
    let (mut sum, mut n) = (0.0, 0.0);
    for row in y0 + 4..y1 - 4 {
        for col in x0 + 4..x1 - 4 {
            let i = (row * a.width as usize + col) * 4;
            for c in 0..3 {
                sum += f64::from(a.rgba[i + c].abs_diff(b.rgba[i + c]));
            }
            n += 3.0;
        }
    }
    sum / n
}

/// The largest step, in levels of 255, between any channel of any pixel of `a` and `b`.
fn largest_step(a: &Picture, b: &Picture) -> u8 {
    a.rgba
        .iter()
        .zip(&b.rgba)
        .map(|(x, y)| x.abs_diff(*y))
        .max()
        .unwrap_or(0)
}

/// The left and the right halves of `rect`.
fn halves(rect: (usize, usize, usize, usize)) -> [(usize, usize, usize, usize); 2] {
    let (x0, y0, x1, y1) = rect;
    let mid = (x0 + x1) / 2;
    [(x0, y0, mid - 4, y1), (mid + 4, y0, x1, y1)]
}

/// The picture shows what the file says: a texture tiled by its transform beside the same
/// texture plain (their columns swapped), a glow through its emissive texture (its bright
/// column lit, its black column dark) against a cube that has none, and a transmissive pane
/// clear where an opaque one hides the wall behind it.
#[test]
fn the_picture_shows_the_transform_the_glow_and_the_glass() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    // Plain: one black and one white column on the front of the cube.
    let mut g = Glb::new();
    g.image(&columns(), 16, 16);
    let mut m = plain("plain", [1.0; 4]);
    m["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index": 0});
    g.doc["materials"] = json!([m]);
    cube_at(&mut g, "Plain");
    r.provide_asset("models/plain.glb", g.bytes());
    // Tiled: scale 2 in u, two pairs of columns.
    let mut g = Glb::new();
    g.image(&columns(), 16, 16);
    let mut m = plain("tiled", [1.0; 4]);
    m["pbrMetallicRoughness"]["baseColorTexture"] = json!({
        "index": 0,
        "extensions": {"KHR_texture_transform": {"scale": [2.0, 1.0]}}
    });
    g.doc["materials"] = json!([m]);
    g.doc["extensionsUsed"] = json!(["KHR_texture_transform"]);
    cube_at(&mut g, "Tiled");
    r.provide_asset("models/tiled.glb", g.bytes());
    // Lamp: an emissive factor through its emissive texture. Dark: no glow.
    let mut g = Glb::new();
    let columns = g.image(&columns(), 16, 16);
    let mut lamp = plain("lamp", [0.05, 0.05, 0.05, 1.0]);
    lamp["emissiveFactor"] = json!([1.0, 0.05, 0.0]);
    lamp["emissiveTexture"] = json!({"index": columns});
    // Dim: 20 cd/m2.
    lamp["extensions"] = json!({"KHR_materials_emissive_strength": {"emissiveStrength": 0.02}});
    g.doc["materials"] = json!([lamp]);
    g.doc["extensionsUsed"] = json!(["KHR_materials_emissive_strength"]);
    cube_at(&mut g, "Lamp");
    r.provide_asset("models/lamp.glb", g.bytes());
    let mut g = Glb::new();
    g.doc["materials"] = json!([plain("dark", [0.05, 0.05, 0.05, 1.0])]);
    cube_at(&mut g, "Dark");
    r.provide_asset("models/dark.glb", g.bytes());
    // Glass: a green wall, and a blue pane in front of it, opaque and transmissive.
    let mut g = Glb::new();
    g.doc["materials"] = json!([plain("wall", [0.1, 0.7, 0.1, 1.0])]);
    g.cuboid("Wall", [-3.0, 0.0, -1.05], [3.0, 2.0, -0.95], 0, None);
    r.provide_asset("models/wall.glb", g.bytes());
    let mut g = Glb::new();
    let mut opaque = plain("opaque", [0.1, 0.2, 1.0, 1.0]);
    opaque["pbrMetallicRoughness"]["roughnessFactor"] = json!(0.1);
    g.doc["materials"] = json!([opaque]);
    g.cuboid("Opaque", [-1.3, 0.0, -0.025], [-0.3, 1.0, 0.025], 0, None);
    r.provide_asset("models/opaque.glb", g.bytes());
    let mut g = Glb::new();
    let mut clear = plain("clear", [0.1, 0.2, 1.0, 1.0]);
    clear["pbrMetallicRoughness"]["roughnessFactor"] = json!(0.05);
    clear["extensions"] = json!({"KHR_materials_transmission": {"transmissionFactor": 0.9}});
    g.doc["materials"] = json!([clear]);
    g.doc["extensionsUsed"] = json!(["KHR_materials_transmission"]);
    g.cuboid("Clear", [0.3, 0.0, -0.025], [1.3, 1.0, 0.025], 0, None);
    r.provide_asset("models/clear.glb", g.bytes());

    // Noon, the two textures. The front of the cube at x = -1.5 spans the columns 58..109
    // (51 px a metre), the one at 1.5 the columns 211..263. At three eighths of the face the
    // plain cube is black and at five eighths white; the tiled cube (two tiles across) is the
    // other way round. Black in the sun keeps the sheen of a rough surface, so the contrast
    // is a factor, not night and day.
    let (p, problems) = picture(
        &mut r,
        &world(
            &[
                ("Plain", "models/plain.glb", -1.5),
                ("Tiled", "models/tiled.glb", 1.5),
            ],
            true,
        ),
        "import-noon.png",
    );
    assert!(
        problems.is_empty() && p.problems.is_empty(),
        "{problems:?} {:?}",
        p.problems
    );
    let (a, b, c, d) = (
        luma(mean_around(&p, 77, 123, 2)),
        luma(mean_around(&p, 90, 123, 2)),
        luma(mean_around(&p, 230, 123, 2)),
        luma(mean_around(&p, 243, 123, 2)),
    );
    assert!(
        a.max(b) > 1.8 * a.min(b) + 20.0,
        "the plain cube shows one black and one white column: {a} {b}"
    );
    assert!(
        c.max(d) > 1.8 * c.min(d) + 20.0,
        "so does the tiled cube: {c} {d}"
    );
    assert_ne!(
        a < b,
        c < d,
        "the transform tiles the texture: plain {a} {b}, tiled {c} {d}"
    );

    // Midnight, the glow: of the factor's colour, through its emissive texture (lit where that
    // is bright: the right column; dark where it is black: the left column), and bright
    // against the cube that has none. Nothing is left out, so nothing is a problem.
    let (p, problems) = picture(
        &mut r,
        &world(
            &[
                ("Lamp", "models/lamp.glb", -1.5),
                ("Dark", "models/dark.glb", 1.5),
            ],
            false,
        ),
        "import-night.png",
    );
    assert!(
        problems.is_empty() && p.problems.is_empty(),
        "{problems:?} {:?}",
        p.problems
    );
    // Five eighths of the lamp's face is the white column; the middle of its black half
    // (which the glare of the white one still reaches) is `unlit`.
    let glow = mean_around(&p, 90, 123, 3);
    let dark = mean_around(&p, 237, 123, 8);
    let unlit = mean_around(&p, 69, 123, 3);
    assert!(
        luma(glow) > 4.0 * luma(dark) + 60.0,
        "the lamp {glow:?} against the dark cube {dark:?}"
    );
    // The night's exposure saturates the face (even at 20 cd/m2), so the colour is an order,
    // not a ratio: red not below green not below blue.
    assert!(
        glow[0] >= glow[1] && glow[1] >= glow[2],
        "towards red, the factor's colour: {glow:?}"
    );
    assert!(
        luma(unlit) < 0.35 * luma(glow),
        "the black column of the emissive texture does not glow: the lamp's black half \
         {unlit:?} against its white half {glow:?}"
    );

    // Noon, the glass: the opaque pane is blue; the transmissive one shows the wall. The
    // panes' centres are at the columns 122 and 198; the bare wall between them at 160.
    let (p, problems) = picture(
        &mut r,
        &world(
            &[
                ("Wall", "models/wall.glb", 0.0),
                ("Opaque", "models/opaque.glb", 0.0),
                ("Clear", "models/clear.glb", 0.0),
            ],
            true,
        ),
        "import-glass.png",
    );
    // A transmission is read, as thin glass: nothing to report.
    assert!(
        problems.is_empty() && p.problems.is_empty(),
        "{problems:?} {:?}",
        p.problems
    );
    let (bare, opaque, clear) = (
        mean_around(&p, 160, 123, 4),
        mean_around(&p, 122, 123, 4),
        mean_around(&p, 198, 123, 4),
    );
    // A smooth pane keeps the sheen of the sky, so blue is a factor over red and a smaller
    // one over green.
    assert!(
        opaque[2] > 1.5 * opaque[0] && opaque[2] > 1.3 * opaque[1],
        "the opaque pane is blue: {opaque:?}"
    );
    // The transmissive pane shows the wall through the tint: as green as the bare wall, blue
    // well under the opaque pane's, and greener than it.
    assert!(
        clear[1] > 0.8 * bare[1] && clear[1] > 1.3 * clear[2],
        "the transmissive pane shows the green wall (bare {bare:?}): {clear:?}"
    );
    assert!(
        clear[2] < 0.8 * opaque[2] && clear[1] > 1.1 * opaque[1],
        "the clear pane {clear:?} against the opaque one {opaque:?}, the bare wall {bare:?}"
    );
}

/// How far, in levels of 255, the picture with the file's tangents may differ from the picture
/// without them where the two frames are the same: the frame built per pixel from screen-space
/// derivatives is the file's up to floating point, and a level moves where a value lies near a
/// boundary of the quantisation. (Measured on the laptop's GPU: 0 over the whole picture; the
/// margin is for another adapter's rounding.)
const FRAME_TOLERANCE: u8 = 2;
/// How far, in levels of 255, the flat half of the quad may move when its frame is turned or
/// mirrored: a flat texel of an 8-bit normal map is 128, not 127.5, a lean of 0.004 that
/// points with the frame, and the picture's glare adds its own rounding. (Measured on the
/// laptop's GPU: 0.02 to 0.68.)
const FLAT_TOLERANCE: f64 = 1.5;

/// The file's tangents, as glTF 2.0 has them: `xyz` the unit tangent along +u, `w` the sign of
/// the bitangent (`cross(normal, tangent) * w`). For the quad of [`Glb::quad`] (u to the
/// right, v down, facing +z), the frame the renderer builds from screen-space derivatives is
/// the tangent (1, 0, 0) with the bitangent up the image, `w` = +1.
const ALONG_U: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
/// The same frame turned a quarter turn about the normal: the tangent up the image, the
/// bitangent towards -u.
const QUARTER_TURN: [f32; 4] = [0.0, 1.0, 0.0, 1.0];
/// Turned half a turn: the tangent and the bitangent both reversed.
const HALF_TURN: [f32; 4] = [-1.0, 0.0, 0.0, 1.0];
/// The tangent as it is, the bitangent's sign turned: the frame mirrored.
const OTHER_SIGN: [f32; 4] = [1.0, 0.0, 0.0, -1.0];

/// A normal-mapped quad of material 0 whose normal map leans by `lean` on its left half and is
/// flat on its right half, with the file's `tangents` when given; the bytes of its file.
fn normal_mapped_quad(lean: [f32; 2], tangents: Option<[f32; 4]>) -> Vec<u8> {
    let mut g = Glb::new();
    let map = g.image(&normal_map(lean), 16, 16);
    let mut m = plain("normal-mapped", [0.6; 4]);
    m["normalTexture"] = json!({"index": map});
    g.doc["materials"] = json!([m]);
    g.quad("Quad", [-0.5, 0.0, 0.0], 1.0, 1.0, 0, tangents);
    g.bytes()
}

/// The file's `TANGENT`: through the node's matrix as a position difference is (the bitangent's
/// sign turned where the node mirrors, as the winding is); a set that is not whole (another
/// count, a value that is not finite, or one triangle of a list without one) is left out, said,
/// and the file still loads.
#[test]
fn a_file_s_tangents_go_through_the_node_transform_or_are_left_out_said() {
    // As the file has them, under a node that is the identity.
    let data = parse(&normal_mapped_quad([0.0; 2], Some(ALONG_U)), &none).unwrap();
    assert_eq!(data.prims[0].tangents, vec![ALONG_U; 6]);
    assert!(data.warnings.is_empty(), "{:?}", data.warnings);
    // Under a node that mirrors x and doubles y: the tangent as a position difference (not
    // normalised here: the renderer normalises it on upload), its sign turned, the winding too.
    let mut g = Glb::new();
    g.doc["materials"] = json!([plain("plain", [0.8; 4])]);
    let node = g.quad("Quad", [0.0; 3], 1.0, 1.0, 0, Some([0.6, 0.8, 0.0, 1.0]));
    // Column-major: x mirrored, y doubled.
    g.doc["nodes"][node]["matrix"] = json!([
        -1.0, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0
    ]);
    let data = parse(&g.bytes(), &none).unwrap();
    assert_eq!(data.prims[0].positions[1], [-1.0, 0.0, 0.0]);
    assert_eq!(
        data.prims[0].tangents,
        vec![[-0.6, 1.6, 0.0, -1.0]; 6],
        "through the 3 x 3 as a position difference is, the sign turned under a mirror"
    );
    assert_eq!(
        data.prims[0].indices,
        [0, 2, 1, 3, 5, 4],
        "the winding turned"
    );
    // A value that is not finite: the set is left out, said.
    let data = parse(
        &normal_mapped_quad([0.0; 2], Some([f32::NAN, 0.0, 0.0, 1.0])),
        &none,
    )
    .unwrap();
    assert!(data.prims[0].tangents.is_empty());
    assert_eq!(
        data.warnings,
        [
            "mesh `Quad`: the `TANGENT` of vertex 0 is not finite; the `TANGENT` is not read, and \
          its normal map is shaded in a frame built per pixel from screen-space derivatives"
                .to_string()
        ]
    );
    // Another count than the primitive has vertices: left out, said.
    let mut g = Glb::new();
    g.doc["materials"] = json!([plain("plain", [0.8; 4])]);
    g.quad("Quad", [0.0; 3], 1.0, 1.0, 0, Some(ALONG_U));
    let short = glb::accessor(
        &mut g.doc,
        &mut g.bin,
        "VEC4",
        4,
        &[1.0, 0.0, 0.0, 1.0].repeat(4),
    );
    g.doc["meshes"][0]["primitives"][0]["attributes"]["TANGENT"] = json!(short);
    let data = parse(&g.bytes(), &none).unwrap();
    assert!(data.prims[0].tangents.is_empty());
    assert_eq!(
        data.warnings,
        [
            "mesh `Quad`: its `TANGENT` has 4 values for 6 vertices; the `TANGENT` is not read, \
          and its normal map is shaded in a frame built per pixel from screen-space derivatives"
                .to_string()
        ]
    );
    // Two triangles of one list, one with the file's tangents and one without: the list has
    // none (a list is all of them or none), said of neither: nothing of the file is lost that
    // another list would have drawn.
    let mut g = Glb::new();
    g.doc["materials"] = json!([plain("plain", [0.8; 4])]);
    g.quad("With", [0.0; 3], 1.0, 1.0, 0, Some(ALONG_U));
    g.quad("Without", [2.0, 0.0, 0.0], 1.0, 1.0, 0, None);
    let data = parse(&g.bytes(), &none).unwrap();
    assert_eq!(data.prims.len(), 1, "one list for the material");
    assert_eq!(data.prims[0].positions.len(), 12);
    assert!(
        data.prims[0].tangents.is_empty(),
        "{:?}",
        data.prims[0].tangents
    );
}

/// A material's emissive texture is its emissive map: the lamp glows where the map is bright
/// (its white column: as the same lamp without the map) and stays dark where it is black (its
/// black column: as the cube that has no glow).
#[test]
fn an_emissive_texture_lights_its_bright_texels_and_leaves_its_black_ones_dark() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    // Mapped: the lamp with its emissive texture, black with a white stripe over the last
    // quarter of u. Even: the same lamp, the factor alone. Dark: no glow.
    let mut g = Glb::new();
    let columns = g.image(&stripe(), 16, 16);
    let mut lamp = plain("lamp", [0.05, 0.05, 0.05, 1.0]);
    lamp["emissiveFactor"] = json!([1.0, 0.05, 0.0]);
    lamp["emissiveTexture"] = json!({"index": columns});
    // Dim: 20 cd/m2.
    lamp["extensions"] = json!({"KHR_materials_emissive_strength": {"emissiveStrength": 0.02}});
    g.doc["materials"] = json!([lamp]);
    g.doc["extensionsUsed"] = json!(["KHR_materials_emissive_strength"]);
    cube_at(&mut g, "Mapped");
    r.provide_asset("models/mapped.glb", g.bytes());
    let mut g = Glb::new();
    let mut lamp = plain("lamp", [0.05, 0.05, 0.05, 1.0]);
    lamp["emissiveFactor"] = json!([1.0, 0.05, 0.0]);
    lamp["extensions"] = json!({"KHR_materials_emissive_strength": {"emissiveStrength": 0.02}});
    g.doc["materials"] = json!([lamp]);
    g.doc["extensionsUsed"] = json!(["KHR_materials_emissive_strength"]);
    cube_at(&mut g, "Even");
    r.provide_asset("models/even.glb", g.bytes());
    let mut g = Glb::new();
    g.doc["materials"] = json!([plain("dark", [0.05, 0.05, 0.05, 1.0])]);
    cube_at(&mut g, "Dark");
    r.provide_asset("models/dark.glb", g.bytes());

    // Midnight. The fronts of the cubes at x = -2, 0 and 2 are centred on the columns 57,
    // 160 and 263 (51 px a metre). Of the mapped cube, whose face spans the columns 31..83,
    // the black is read at a quarter of the face (column 44) and the stripe at seven eighths
    // (column 76).
    let (p, problems) = picture(
        &mut r,
        &world(
            &[
                ("Mapped", "models/mapped.glb", -2.0),
                ("Even", "models/even.glb", 0.0),
                ("Dark", "models/dark.glb", 2.0),
            ],
            false,
        ),
        "import-emissive-map.png",
    );
    assert!(
        problems.is_empty() && p.problems.is_empty(),
        "{problems:?} {:?}",
        p.problems
    );
    let (mapped_left, mapped_right) = (mean_around(&p, 44, 123, 3), mean_around(&p, 76, 123, 2));
    let (even_left, even_right) = (mean_around(&p, 147, 123, 3), mean_around(&p, 173, 123, 3));
    let dark = mean_around(&p, 263, 123, 6);
    eprintln!(
        "emissive map: mapped left {mapped_left:?} right {mapped_right:?}; even left \
         {even_left:?} right {even_right:?}; dark {dark:?}"
    );
    let (left, right, even, dark) = (
        luma(mapped_left),
        luma(mapped_right),
        luma(even_right),
        luma(dark),
    );
    // The factor alone glows evenly; the dark cube does not.
    assert!(
        (luma(even_left) - even).abs() < 0.1 * even + 6.0,
        "the factor alone is even: {even_left:?} {even_right:?}"
    );
    // Through the map: the white column glows as the factor alone does (the night's exposure
    // compresses both, so alike within a sixth and a few levels), the black column does not:
    // as dark as the cube that has no glow.
    assert!(
        (right - even).abs() < even / 6.0 + 12.0,
        "the white column of the map glows like the factor alone: {mapped_right:?} {even_right:?}"
    );
    assert!(
        left < 1.5 * dark + 12.0,
        "the black column of the map does not glow: {mapped_left:?} against the cube without a \
         glow {dark:?}"
    );
    assert!(
        right > 4.0 * left + 60.0 && right > 4.0 * dark + 60.0,
        "lit where the map is bright, dark where it is black: {left} {right} {dark}"
    );
    // Towards the factor's colour, red (an order at the night's exposure, not a ratio).
    assert!(
        mapped_right[0] >= mapped_right[1] && mapped_right[1] >= mapped_right[2],
        "towards red: {mapped_right:?}"
    );
}

/// A quad with a normal map that leans on its left half and is flat on its right half, drawn
/// at 15:00 with the file's tangents (`none`: without them, `file`: the frame the renderer
/// builds itself, `quarter`, `half`, `sign`: that frame turned or mirrored). The pictures are
/// written next to each other for a person to look at, and compared: `file` must be `none`'s
/// picture within [`FRAME_TOLERANCE`], and every other frame must draw the leaned half
/// another way, by more than that, while the flat half stays as it was.
#[test]
fn the_file_s_tangents_give_the_normal_map_its_frame() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let cases: [(&str, Option<[f32; 4]>); 5] = [
        ("none", None),
        ("file", Some(ALONG_U)),
        ("quarter", Some(QUARTER_TURN)),
        ("half", Some(HALF_TURN)),
        ("sign", Some(OTHER_SIGN)),
    ];
    let mut paths = Vec::new();
    for (name, tangents) in cases {
        let path = format!("models/quad-{name}.glb");
        r.provide_asset(&path, normal_mapped_quad([0.5, 0.35], tangents));
        paths.push(path);
    }
    let empty = world_at(&[], 15.0);
    let (bare, _) = picture(&mut r, &empty, "import-tangents-empty.png");
    let mut pictures = Vec::new();
    for (path, (name, _)) in paths.iter().zip(&cases) {
        let (p, problems) = picture(
            &mut r,
            &world_at(&[("Quad", path, 0.0)], 15.0),
            &format!("import-tangents-{name}.png"),
        );
        assert!(
            problems.is_empty() && p.problems.is_empty(),
            "{name}: {problems:?} {:?}",
            p.problems
        );
        pictures.push(p);
    }
    // For a person, left to right with a gap between them: without the file's tangents, with
    // them (the same picture), with the bitangent's sign turned (the lean mirrored), and with
    // the frame turned a quarter (the lean moved a quarter round: brighter than the flat half).
    let (p, problems) = picture_with(
        &mut r,
        &world_at(
            &[
                ("None", &paths[0], -1.95),
                ("File", &paths[1], -0.65),
                ("Sign", &paths[4], 0.65),
                ("Quarter", &paths[2], 1.95),
            ],
            15.0,
        ),
        "import-tangents.png",
        Camera {
            position: [0.0, 1.0, 4.4],
            target: [0.0, 0.5, 0.0],
            fov_y_deg: 50.0,
        },
        [640, 480],
    );
    assert!(problems.is_empty() && p.problems.is_empty(), "{problems:?}");

    let rect = thing_in(&pictures[0], &bare, 6).expect("the quad stands out of the empty world");
    let [left, right] = halves(rect);
    let luma_of = |i: usize| {
        [
            mean_luma(&pictures[i], left),
            mean_luma(&pictures[i], right),
        ]
    };
    for (i, (name, _)) in cases.iter().enumerate() {
        eprintln!(
            "tangents {name}: luma of the halves {:?}, mean step from none {:.3} / {:.3}, largest {}",
            luma_of(i),
            mean_step(&pictures[i], &pictures[0], left),
            mean_step(&pictures[i], &pictures[0], right),
            largest_step(&pictures[i], &pictures[0])
        );
    }
    // The normal map shades: without tangents the leaned half is not the flat one.
    let none = luma_of(0);
    assert!(
        (none[0] - none[1]).abs() > 12.0,
        "the normal map leans the left half: {none:?}"
    );
    // The file's frame is the renderer's: the same picture, within the tolerance.
    let mut compared = Vec::new();
    for (i, name) in [(1usize, "file"), (2, "quarter"), (3, "half"), (4, "sign")] {
        let step = largest_step(&pictures[i], &pictures[0]);
        let (leaned, flat) = (
            mean_step(&pictures[i], &pictures[0], left),
            mean_step(&pictures[i], &pictures[0], right),
        );
        compared.push((name, step, leaned, flat));
    }
    let (_, step, leaned, flat) = compared[0];
    assert!(
        step <= FRAME_TOLERANCE,
        "the file's tangents, the frame the renderer builds: largest step {step} > {FRAME_TOLERANCE}; {:?}",
        compared
    );
    assert!(
        leaned <= FRAME_TOLERANCE as f64 && flat <= FRAME_TOLERANCE as f64,
        "the file's tangents, the frame the renderer builds: mean step {leaned} / {flat}; {:?}",
        compared
    );
    for (name, _, leaned, flat) in &compared[1..] {
        assert!(
            *leaned > FRAME_TOLERANCE as f64,
            "{name}: the leaned half with other tangents differs from the frame the renderer \\
             builds by a mean step of {leaned}; {:?}",
            compared
        );
        assert!(
            *flat <= FLAT_TOLERANCE,
            "{name}: the flat half is the same in every frame (mean step {flat}); {:?}",
            compared
        );
    }
}
