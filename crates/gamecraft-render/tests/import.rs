//! What a glTF file may assume, at the renderer (`design/projects.md`): the conventions (Y up,
//! metres, -Z forward, nothing converted) hold for the vertices the renderer uploads; a
//! texture transform (`KHR_texture_transform`) is applied to the texture coordinates; a
//! transmission (`KHR_materials_transmission`) is read as thin glass; an emissive texture is
//! not read and is said; and a file the engine cannot draw is refused with its reason. The
//! same read from the pixels of pictures on a real GPU (skips without an adapter, fails with
//! `GAMECRAFT_REQUIRE_GPU=1`): a texture tiled by its transform beside the same texture
//! plain, a glow of its emissive factor alone where the file also has an emissive texture, and
//! a pane clear where an opaque one hides what is behind it. The models and their texture are
//! built in the test.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::model::parse;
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

/// The sentence of a lamp's emissive texture, as every reader says it.
const EMISSIVE_TEXTURE: &str = "material `lamp` has an emissive texture, which the engine does \
                                not read: it glows with its emissive factor and strength alone";

/// A transmission is read (a note of `model.check`, not a warning: nothing is lost that it
/// says); an emissive texture is left out and said, in the warnings of the model, which a
/// picture shows among its problems.
#[test]
fn what_is_left_out_is_among_the_model_s_warnings() {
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
    assert_eq!(data.materials[1].transmission, 0.9);
    assert!(!data.materials[1].glass, "not named like glass");
    assert_eq!(data.warnings, [EMISSIVE_TEXTURE.to_string()]);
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
    let problems = r.sync(world, None);
    let p = r
        .render(&PictureRequest {
            width: 320,
            height: 240,
            camera: CAMERA,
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

/// The picture shows what the file says: a texture tiled by its transform beside the same
/// texture plain (their columns swapped), a glow of its emissive factor alone where the file
/// also has an emissive texture, and a transmissive pane clear where an opaque one hides the
/// wall behind it.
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
    // Lamp: an emissive factor with an emissive texture that is not read. Dark: no glow.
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

    // Midnight, the glow: of the factor's colour, uniform (not of its texture), and bright
    // against the cube that has none.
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
    // What the file's emissive texture loses is a problem of the picture too, once.
    assert!(
        problems.len() == 1 && problems[0].contains(EMISSIVE_TEXTURE),
        "{problems:?}"
    );
    assert!(
        p.problems.len() == 1 && p.problems[0].contains(EMISSIVE_TEXTURE),
        "{:?}",
        p.problems
    );
    let glow = mean_around(&p, 83, 123, 8);
    let dark = mean_around(&p, 237, 123, 8);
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
    let (mut least, mut most) = (f64::MAX, 0.0f64);
    for row in 115..132 {
        for col in 75..92 {
            let i = (row * p.width as usize + col) * 4;
            let l = luma([
                f64::from(p.rgba[i]),
                f64::from(p.rgba[i + 1]),
                f64::from(p.rgba[i + 2]),
            ]);
            least = least.min(l);
            most = most.max(l);
        }
    }
    assert!(
        least > 0.6 * most,
        "the glow does not show the emissive texture (least {least}, most {most})"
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
