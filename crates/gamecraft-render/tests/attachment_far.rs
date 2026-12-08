//! A mount that is drawn as far as its root is in the far level of its cell with the root,
//! merged like the model's own parts, on a real GPU; a mount that ended earlier, at its own
//! draw distance, is not put back far away; and the merged mesh is made again when a mount
//! comes off. Asserted on the numbers the renderer reports with a picture (`Picture::stats`)
//! and a still (`attachment-far.png`, with a near one beside it to compare). A plant in the
//! rigs' cell is in the merged mesh with the mounts (`hlod_plants.rs` has the plants alone).
//! The GPU tests skip without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`). The
//! models are built in the test: unit cubes, in nodes named `<object>_LOD<n>`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::attachments::{Attachment, DrawDistance, Socket};
use gamecraft_world::{Component, EntityDraft, Model, Plant, World};
use glam::Vec3;
use serde_json::json;
use std::sync::{Mutex, MutexGuard, OnceLock};

const RIG: &str = "models/rig.glb";
const CAP: &str = "models/cap.glb";
/// The rig's socket, in the middle of its top: where the cap stands.
const TOP: [f64; 3] = [1.5, 1.0, 0.0];
/// Triangles of each level of the two models, finest first.
const RIG_TRIANGLES: [u64; 2] = [36, 12];
const CAP_TRIANGLES: [u64; 2] = [24, 12];
/// The rig's distances: fine to 30 m, drawn to 300 m, so its cell's merged mesh takes over at
/// 300 (never under that).
const RIG_DRAW_M: f64 = 300.0;
/// The cap's own draw distance, from its file: it ends there when it is not drawn as far as
/// its root.
const CAP_DRAW_M: f64 = 120.0;
/// Both rigs are ten times their file: a 30 m rig and a cap of 12 m, far enough to see in a
/// still from where the far level shows.
const SCALED: f64 = 10.0;
/// The second rig, clear of the first.
const BESIDE: f64 = 120.0;
/// The cap's own scale.
const CAP_SCALE: f64 = 6.0;

/// One level of a test model: a node named `name` whose mesh is `cubes` unit cubes side by
/// side along x, under the node's `scale`.
struct Level {
    name: &'static str,
    cubes: usize,
    scale: [f64; 3],
}

fn node(name: &'static str, cubes: usize, scale: [f64; 3]) -> Level {
    Level { name, cubes, scale }
}

/// Corner `corner` (0 to 5) of side `face` of the unit cube at x = `b`, standing on y = 0,
/// counter-clockwise from outside.
fn corner(face: usize, corner: usize, b: usize) -> [f32; 3] {
    let (axis, sign) = [
        (0, 0.0f32),
        (0, 1.0),
        (1, 0.0),
        (1, 1.0),
        (2, 0.0),
        (2, 1.0),
    ][face];
    let (a, c) = match axis {
        0 => (1, 2),
        1 => (2, 0),
        _ => (0, 1),
    };
    let (u, v) = [
        (0.0, 0.0),
        (1.0, 0.0),
        (1.0, 1.0),
        (0.0, 0.0),
        (0.0, 1.0),
        (1.0, 1.0),
    ][corner];
    let mut p = [0.0; 3];
    p[axis] = sign;
    p[a] = u;
    p[c] = v;
    p[0] += b as f32;
    p
}

/// A GLB without materials: the `levels` as the nodes of its scene, a `socket_top` node at
/// `socket` when one is given, and `draw_m` as its own draw distance when one is.
fn glb(levels: &[Level], socket: Option<[f64; 3]>, draw_m: Option<f64>) -> Vec<u8> {
    let extras = draw_m.map(|d| json!({"gamecraft": {"draw_distance_m": d}}));
    let mut bin: Vec<u8> = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let mut meshes = Vec::new();
    let mut nodes = Vec::new();
    for l in levels {
        let offset = bin.len();
        for b in 0..l.cubes {
            for face in 0..6 {
                for k in 0..6 {
                    for v in corner(face, k, b) {
                        bin.extend_from_slice(&v.to_le_bytes());
                    }
                }
            }
        }
        views.push(json!({"buffer": 0, "byteOffset": offset, "byteLength": bin.len() - offset}));
        accessors.push(json!({
            "bufferView": views.len() - 1,
            "componentType": 5126,
            "count": l.cubes * 36,
            "type": "VEC3",
            "min": [0.0, 0.0, -0.5],
            "max": [l.cubes, 1.0, 0.5],
        }));
        meshes.push(json!({"primitives": [{"attributes": {"POSITION": accessors.len() - 1}}]}));
        nodes.push(json!({"name": l.name, "scale": l.scale, "mesh": meshes.len() - 1}));
    }
    if let Some(at) = socket {
        nodes.push(json!({"name": "socket_top", "translation": at}));
    }
    let doc = json!({
        "asset": {"version": "2.0", "extras": extras},
        "scene": 0,
        "scenes": [{"nodes": (0..nodes.len()).collect::<Vec<_>>()}],
        "nodes": nodes,
        "meshes": meshes,
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": views,
        "accessors": accessors,
    });
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// The rig's file: three cubes at its finest level and one three times as wide at its
/// coarsest, with the `socket_top` node at [`TOP`].
fn rig_glb() -> Vec<u8> {
    glb(
        &[
            node("Rig_LOD0", 3, [1.0; 3]),
            node("Rig_LOD1", 1, [3.0, 1.0, 1.0]),
        ],
        Some(TOP),
        None,
    )
}

/// The cap's file: two cubes at its finest level and one twice as wide at its coarsest, with
/// the cap's own draw distance ([`CAP_DRAW_M`]).
fn cap_glb() -> Vec<u8> {
    glb(
        &[node("Cap_LOD0", 2, [0.3; 3]), node("Cap_LOD1", 1, [0.6; 3])],
        None,
        Some(CAP_DRAW_M),
    )
}

/// The vertices of every primitive of a GLB, in the file's order, as the renderer reads them
/// (`model.rs`): one level's row of cubes per primitive.
fn levels_of(file: &[u8]) -> Vec<Vec<[f32; 3]>> {
    let (doc, blob) = gamecraft_project::model::open(file).unwrap();
    let buffers = vec![blob];
    let data = |b: gltf::Buffer| buffers.get(b.index()).and_then(|d| d.as_deref());
    let mut levels: Vec<Vec<[f32; 3]>> = Vec::new();
    for mesh in doc.meshes() {
        for prim in mesh.primitives() {
            let reader = prim.reader(data);
            levels.push(reader.read_positions().unwrap().collect());
        }
    }
    levels
}

/// The cubes of the two files are whole: every triangle of every cube faces out of it, by the
/// right-hand rule on its edges. The renderer takes counter-clockwise as the front of a
/// triangle and culls the back faces, so a side shows as a full square only when both its
/// triangles do; the table this file had until 2026-12-08 wound one of the two the other way
/// on every side, and a cube showed as half of each of its sides. And a level holds the
/// triangles the pictures are checked against ([`RIG_TRIANGLES`], [`CAP_TRIANGLES`]): 36
/// vertices, 12 triangles, a cube. Without a GPU.
#[test]
fn the_cubes_of_the_models_are_whole_and_count_what_the_pictures_check() {
    for (asset, file, triangles) in [
        (RIG, rig_glb(), RIG_TRIANGLES),
        (CAP, cap_glb(), CAP_TRIANGLES),
    ] {
        let levels = levels_of(&file);
        assert_eq!(
            levels.len(),
            triangles.len(),
            "{asset}: a primitive a level"
        );
        for (k, (vertices, want)) in levels.iter().zip(triangles).enumerate() {
            let cubes = vertices.len() / 36;
            assert_eq!(
                vertices.len(),
                36 * cubes,
                "{asset}, level {k}: whole cubes"
            );
            assert_eq!(
                vertices.len() / 3,
                usize::try_from(want).unwrap(),
                "{asset}, level {k}: its triangles"
            );
            for (i, cube) in vertices.chunks(36).enumerate() {
                let centre = Vec3::new(i as f32 + 0.5, 0.5, 0.5);
                for t in cube.chunks_exact(3) {
                    let (p, q, r) = (Vec3::from(t[0]), Vec3::from(t[1]), Vec3::from(t[2]));
                    // Where the front of the triangle faces, by the right-hand rule.
                    let front = (q - p).cross(r - p);
                    let out = (p + q + r) / 3.0 - centre;
                    assert!(
                        front.dot(out) > 0.0,
                        "{asset}, level {k}, cube {i}: the triangle {t:?} faces {front:?}, out \
                         of the cube is {out:?}"
                    );
                }
            }
        }
    }
}

/// A world without terrain, with two rigs side by side, each with a cap six times its file
/// (36 m: a cube ten pixels wide from 4 km) on its socket `top`: the first's drawn as far as
/// its root (`draw_distance: "root"`), the second's with its own draw distance (its file's:
/// well under the rig's).
/// Without `first`, the first rig carries no cap.
fn world(first: Option<DrawDistance>, second: Option<DrawDistance>) -> World {
    let mut w = World::new("attachment-far", 1);
    w.set_model_sockets(
        [(
            RIG.to_string(),
            [(
                "top".to_string(),
                Socket {
                    position: TOP,
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    hides: Vec::new(),
                    joint: None,
                    local: Default::default(),
                    covers: Vec::new(),
                },
            )]
            .into_iter()
            .collect(),
        )]
        .into_iter()
        .collect(),
    );
    for (x, how) in [(0.0, first), (BESIDE, second)] {
        let mut rig = Model::of(RIG);
        rig.lod_distances_m = Some(vec![30.0]);
        rig.draw_distance_m = Some(RIG_DRAW_M);
        if let Some(how) = how {
            let mut cap = Attachment::new("top", CAP);
            cap.scale = CAP_SCALE;
            cap.draw_distance = how;
            rig.attachments = vec![cap];
        }
        w.add_entity(EntityDraft {
            name: "Rig".into(),
            position: [x, 0.0, 0.0],
            scale: gamecraft_world::Scale {
                x: SCALED,
                y: SCALED,
                z: SCALED,
            },
            components: vec![Component::Model(rig)],
            ..EntityDraft::default()
        })
        .unwrap();
    }
    w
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

/// A camera between the two rigs, `z` metres in front of them, looking at the first one's
/// socket, 5 degrees: the renderer counts a narrow field as a lens that magnifies, so from
/// `NEAR_M` (300 m: a 25 m look, the finest levels) and `FAR_M` (4000 m: it reads as 333 m,
/// past the take-over at 300) the same lens shows both.
const NEAR_M: f64 = 300.0;
const FAR_M: f64 = 4000.0;

fn looking_from(z: f64) -> Camera {
    Camera {
        position: [60.0, 20.0, z],
        target: [TOP[0] * SCALED, TOP[1] * SCALED, 0.0],
        fov_y_deg: 5.0,
    }
}

fn picture(r: &mut WorldRenderer, camera: Camera, size: (u32, u32)) -> Picture {
    r.render(&PictureRequest {
        width: size.0,
        height: size.1,
        camera,
        time_s: 36000.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
}

/// Triangles the view pass submits with nothing but the sky: the base every model adds to.
fn baseline(r: &mut WorldRenderer, camera: Camera) -> u64 {
    r.sync(&World::new("sky", 1), None);
    picture(r, camera, (320, 240)).stats.forward_triangles
}

/// The row of `asset` in the models of a picture.
fn row<'a>(p: &'a Picture, asset: &str) -> &'a gamecraft_render::ModelStats {
    p.stats
        .models
        .iter()
        .find(|m| m.asset == asset)
        .unwrap_or_else(|| {
            panic!(
                "{asset} is not among the models of the picture: {:?}",
                p.stats.models
            )
        })
}

/// Writes a still under `GAMECRAFT_OUT_DIR`, else `out/` at the workspace root.
fn still(name: &str, p: &Picture, size: (u32, u32)) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out"),
        std::path::PathBuf::from,
    );
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(name), encode_png(&p.rgba, size.0, size.1).unwrap()).unwrap();
}

/// What the two pictures of a world say: from near (the first rig's finest level and its
/// cap's, drawn as their own items) and from far (past the cells' take-over at 300: the
/// merged mesh of each cell, both rigs in view).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Seen {
    /// Triangles the rigs' own items and the caps' draw near (the first rig's: the second
    /// is out of view) and far.
    near: (u64, u64),
    far: (u64, u64),
    /// Triangles the merged meshes submit far.
    far_mesh: u64,
    /// Triangles the view pass submits with the world, less the sky's, the merged meshes
    /// included: near and far.
    forward: (u64, u64),
}

fn look(r: &mut WorldRenderer, w: &World, stills: bool) -> Seen {
    assert_eq!(r.sync(w, None), Vec::<String>::new());
    let near_base = baseline(r, looking_from(NEAR_M));
    assert_eq!(r.sync(w, None), Vec::<String>::new());
    let p = picture(r, looking_from(NEAR_M), (640, 360));
    let near = (
        row(&p, RIG).levels.iter().map(|l| l.triangles).sum::<u64>(),
        row(&p, CAP).levels.iter().map(|l| l.triangles).sum::<u64>(),
    );
    let forward_near = p.stats.forward_triangles - near_base;
    // The stills are of the first world: the mount as far as its root, and the other.
    if stills {
        still("attachment-far-near.png", &p, (640, 360));
    }
    let far_base = baseline(r, looking_from(FAR_M));
    assert_eq!(r.sync(w, None), Vec::<String>::new());
    let p = picture(r, looking_from(FAR_M), (640, 360));
    let far = (
        row(&p, RIG).levels.iter().map(|l| l.triangles).sum::<u64>(),
        row(&p, CAP).levels.iter().map(|l| l.triangles).sum::<u64>(),
    );
    let forward_far = p.stats.forward_triangles - far_base;
    let seen = Seen {
        near,
        far,
        far_mesh: p.stats.hlod.triangles,
        forward: (forward_near, forward_far),
    };
    if stills {
        still("attachment-far.png", &p, (640, 360));
    }
    seen
}

#[test]
fn a_mount_drawn_as_far_as_its_root_is_merged_into_the_far_level_with_it() {
    // Near, the cap draws as its own item whatever it says; far, past the take-over, only the
    // merged meshes draw: each rig's coarsest level, and the cap drawn as far as its root with
    // the first. The second's cap ended at its file's 120 m on the way and is not put back.
    let both = Seen {
        near: (RIG_TRIANGLES[0], CAP_TRIANGLES[0]),
        far: (0, 0),
        far_mesh: 2 * RIG_TRIANGLES[1] + CAP_TRIANGLES[1],
        forward: (
            RIG_TRIANGLES[0] + CAP_TRIANGLES[0],
            2 * RIG_TRIANGLES[1] + CAP_TRIANGLES[1],
        ),
    };
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    r.provide_asset(RIG, rig_glb());
    r.provide_asset(CAP, cap_glb());
    let seen = look(
        &mut r,
        &world(Some(DrawDistance::Root), Some(DrawDistance::Own)),
        true,
    );
    assert_eq!(seen, both, "as far as its root: merged; its own: not");
    // The first cap comes off: the cell is made again without it. The second's stays what it
    // was.
    let bare = Seen {
        // The only cap left is on the second rig, out of the near view.
        near: (RIG_TRIANGLES[0], 0),
        far_mesh: 2 * RIG_TRIANGLES[1],
        forward: (RIG_TRIANGLES[0], 2 * RIG_TRIANGLES[1]),
        ..both
    };
    let seen = look(&mut r, &world(None, Some(DrawDistance::Own)), false);
    assert_eq!(seen, bare, "a mount taken off is out of the merged mesh");
    // And back on.
    let seen = look(
        &mut r,
        &world(Some(DrawDistance::Root), Some(DrawDistance::Own)),
        false,
    );
    assert_eq!(seen, both, "mounted again: in it again");
    // Both as far as their roots: both merged.
    let seen = look(
        &mut r,
        &world(Some(DrawDistance::Root), Some(DrawDistance::Root)),
        false,
    );
    assert_eq!(
        (seen.far_mesh, seen.forward.1),
        (
            2 * RIG_TRIANGLES[1] + 2 * CAP_TRIANGLES[1],
            2 * RIG_TRIANGLES[1] + 2 * CAP_TRIANGLES[1]
        ),
        "{seen:?}"
    );
}

/// What the view from `from_m` says of a world's merged meshes: the triangles of its far
/// levels, how many plants they hold and the triangles of those.
fn far_level(r: &mut WorldRenderer, w: &World, from_m: f64) -> (u64, usize, u64) {
    assert_eq!(r.sync(w, None), Vec::<String>::new());
    let p = picture(r, looking_from(from_m), (320, 240));
    (
        p.stats.hlod.triangles,
        p.stats.hlod.plants,
        p.stats.hlod.plant_triangles,
    )
}

/// How far away the view of the cell with the oak is. A cell takes over by its nearest point
/// to the eye, and through the 5 degree lens every distance reads 13 times shorter: from
/// `FAR_M` the rigs' cell is 302 m away, 2 m past the 300 it takes over at, and the oak's
/// crown, 60 m towards the eye, takes that from it. From here the cell is 444 m away, however
/// far its merged mesh reaches.
const WITH_OAK_M: f64 = 6000.0;

/// A plant in the rigs' cell, beside them: the merged mesh of the far level holds the plant's
/// farthest level and the mounts together, the plants since 2026-12-07 (`hlod_plants.rs`),
/// the mounts since the same day (this file): the level's triangles are the rigs' and the
/// mounts' and the plant's, and taking the mounts off takes exactly the mounts' triangles
/// out of it, the plant's staying what they were.
#[test]
fn a_plant_and_the_mounts_of_one_cell_are_both_in_its_far_level() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    r.provide_asset(RIG, rig_glb());
    r.provide_asset(CAP, cap_glb());
    let with_a_plant = |first: Option<DrawDistance>, second: Option<DrawDistance>| {
        let mut w = world(first, second);
        w.add_entity(EntityDraft {
            name: "Oak".into(),
            // The rigs' cell: between the two of them.
            position: [60.0, 0.0, 60.0],
            components: vec![Component::Plant(Plant {
                species: "quercus-robur".into(),
                seed: 7,
                growth: 1.0,
                leaf_density_per_m: None,
            })],
            ..EntityDraft::default()
        })
        .unwrap();
        w
    };
    // Both caps drawn as far as their roots: in the merged mesh with the rigs and the oak.
    let (mounted, plants, plant_triangles) = far_level(
        &mut r,
        &with_a_plant(Some(DrawDistance::Root), Some(DrawDistance::Root)),
        WITH_OAK_M,
    );
    assert_eq!(plants, 1, "the oak is in the far level");
    assert!(plant_triangles > 0, "{plant_triangles}");
    assert_eq!(
        mounted,
        2 * RIG_TRIANGLES[1] + 2 * CAP_TRIANGLES[1] + plant_triangles,
        "the rigs, both caps and the oak"
    );
    // The caps off: the rigs and the oak. The oak's triangles are what they were: the mounts
    // changed nothing of the plants.
    let (bare, plants, oak_again) = far_level(&mut r, &with_a_plant(None, None), WITH_OAK_M);
    assert_eq!((plants, oak_again), (1, plant_triangles));
    assert_eq!(bare, mounted - 2 * CAP_TRIANGLES[1], "only the caps left");
}
