//! A name with one level on the renderer's side: a node named `<object>_LOD0` whose object has
//! no coarser level in the file is drawn at level 0 alone, near the camera; the coarse level
//! of the picture and the merged far level of a cell hold nothing of it, as a LOD group of
//! Unity or Unreal draws only the renderers of its own level. What a mount hides is left out
//! on top of it, and a model that is not visible draws nothing anywhere. Asserted on the CPU
//! (`model::parse`, the walk the renderer uploads from, against the host's `inspect`) and on a
//! real GPU on the numbers the renderer reports (`Picture::stats`), checked against what it
//! submitted. The GPU tests skip without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`).
//! The models are built in the test: meshes of unit cubes.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_project::textures::pack_glb;
use gamecraft_render::model;
use gamecraft_render::{Camera, LevelCount, Picture, PictureRequest, WorldRenderer, headless_gpu};
use gamecraft_world::{Component, EntityDraft, Model, World};
use serde_json::{Value, json};
use std::sync::{Mutex, MutexGuard, OnceLock};

const ASSET: &str = "models/thing.glb";

/// Triangles of each level of the model with the lone name: the body (3 cubes) at level 0
/// only; the roof's levels each 1 cube; the slab of no level at both.
const LONE: [u64; 2] = [60, 24];
/// The same model with a coarser twin for the body (1 cube): the work-around a pack can use.
const TWINS: [u64; 2] = [60, 36];

/// A node of the test models.
struct Node {
    name: &'static str,
    mesh: Option<usize>,
    translation: [f64; 3],
}

fn node(name: &'static str, mesh: Option<usize>) -> Node {
    Node {
        name,
        mesh,
        translation: [0.0; 3],
    }
}

/// A GLB with a mesh per count of `boxes` (unit cubes side by side along x, 12 triangles
/// each, no material) and the `nodes` over them showing `roots`.
fn glb(boxes: &[usize], nodes: &[Node], roots: &[usize]) -> Vec<u8> {
    let mut bin: Vec<u8> = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let mut meshes = Vec::new();
    for &count in boxes {
        let offset = bin.len();
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for b in 0..count {
            for face in 0..6 {
                for corner in 0..6 {
                    let p = corner_of(face, corner, b);
                    for k in 0..3 {
                        lo[k] = lo[k].min(p[k]);
                        hi[k] = hi[k].max(p[k]);
                        bin.extend_from_slice(&p[k].to_le_bytes());
                    }
                }
            }
        }
        views.push(json!({"buffer": 0, "byteOffset": offset, "byteLength": bin.len() - offset}));
        accessors.push(json!({
            "bufferView": views.len() - 1,
            "componentType": 5126,
            "count": count * 36,
            "type": "VEC3",
            "min": lo,
            "max": hi
        }));
        meshes.push(json!({"primitives": [{"attributes": {"POSITION": accessors.len() - 1}}]}));
    }
    let nodes_json: Vec<Value> = nodes
        .iter()
        .map(|n| {
            let mut value = json!({"name": n.name});
            if let Some(mesh) = n.mesh {
                value["mesh"] = json!(mesh);
            }
            if n.translation != [0.0; 3] {
                value["translation"] = json!(n.translation);
            }
            value
        })
        .collect();
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": roots}],
        "nodes": nodes_json,
        "meshes": meshes,
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": views,
        "accessors": accessors,
    });
    pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// Corner `corner` (0 to 5) of side `face` of a unit cube at x = `b`, standing on y = 0,
/// counter-clockwise from outside.
fn corner_of(face: usize, corner: usize, b: usize) -> [f32; 3] {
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

/// A building as an exporter writes it before its body has a coarser level: `Body_LOD0` with
/// no twin, a roof of two levels, and a slab of no level.
fn lone() -> Vec<u8> {
    glb(
        &[3, 1, 1, 1],
        &[
            node("Body_LOD0", Some(0)),
            node("Roof_LOD0", Some(1)),
            node("Roof_LOD1", Some(2)),
            node("Slab", Some(3)),
        ],
        &[0, 1, 2, 3],
    )
}

/// The same with a coarser twin for the body: every object has both levels.
fn twins() -> Vec<u8> {
    glb(
        &[3, 1, 1, 1, 1],
        &[
            node("Body_LOD0", Some(0)),
            node("Body_LOD1", Some(1)),
            node("Roof_LOD0", Some(2)),
            node("Roof_LOD1", Some(3)),
            node("Slab", Some(4)),
        ],
        &[0, 1, 2, 3, 4],
    )
}

/// The levels `k` of a mask, lowest first.
fn levels_of(mask: u8) -> Vec<usize> {
    (0..8).filter(|k| mask >> k & 1 == 1).collect()
}

// ------------------------------------------------------------------------ the file, on the CPU

#[test]
fn the_file_says_at_which_levels_a_lone_name_is_drawn_as_the_host_reads_it() {
    let bytes = lone();
    let m = model::parse(&bytes, &|_: &str| None).unwrap();
    let s = gamecraft_project::inspect(&bytes, &|_: &str| None).unwrap();
    assert_eq!(m.lods.read.levels, 2);
    assert_eq!(
        (m.lods.read.triangles.clone(), s.lod.triangles.clone()),
        (LONE.to_vec(), LONE.to_vec()),
        "the renderer and the host count the same"
    );
    assert_eq!((m.triangles(), m.triangles_at(1)), (60, Some(24)));
    // Per prim of the upload, in the order the walk meets them (the scene is walked from its
    // last root): the slab at both levels, then the roof's finest level, the roof's coarse
    // level, and the body joined to the list of the same material and levels as the roof's
    // finest: at level 0 alone.
    let drawn: Vec<(usize, Vec<usize>)> = m
        .prims
        .iter()
        .zip(&m.lods.drawn_at)
        .map(|(prim, &mask)| (prim.indices.len() / 3, levels_of(mask)))
        .collect();
    assert_eq!(
        drawn,
        vec![(12, vec![0, 1]), (12 + 36, vec![0]), (12, vec![1])],
        "{drawn:?}"
    );
    assert_eq!(m.lods.drawn_at, vec![0b11, 0b01, 0b10], "{:?}", m.lods);
    assert_eq!(m.lods.read.warnings, s.lod.warnings);
    assert_eq!(s.lod.warnings.len(), 1, "{:?}", s.lod.warnings);
    assert!(
        s.lod.warnings[0].starts_with("`Body` has `_LOD0` only"),
        "{:?}",
        s.lod.warnings
    );
    // What a mount hides is left out on top of the rule: the roof gone at both levels leaves
    // the body at level 0 and the slab; the body gone leaves the roof and the slab.
    let hidden = |names: &[&str]| {
        let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
        model::parse_hidden(&bytes, &|_: &str| None, &names).unwrap()
    };
    let m = hidden(&["Roof"]);
    assert_eq!(
        (m.lods.read.triangles.clone(), m.triangles_at(1)),
        (vec![48, 12], Some(12)),
        "{:?}",
        m.lods
    );
    let m = hidden(&["Body"]);
    assert_eq!(m.lods.read.triangles, vec![24, 24], "{:?}", m.lods);
    let m = hidden(&["Body", "Roof"]);
    assert_eq!(m.lods.read.triangles, vec![12, 12], "{:?}", m.lods);
    // The work-around: with a coarser twin the body is drawn at both levels and nothing is
    // said.
    let bytes = twins();
    let m = model::parse(&bytes, &|_: &str| None).unwrap();
    let s = gamecraft_project::inspect(&bytes, &|_: &str| None).unwrap();
    assert_eq!(
        (m.lods.read.triangles.clone(), s.lod.triangles.clone()),
        (TWINS.to_vec(), TWINS.to_vec())
    );
    assert!(
        m.lods.read.warnings.is_empty(),
        "{:?}",
        m.lods.read.warnings
    );
    // A model of no `_LOD` name at all is as before: one level, everything in it.
    let crate_ = model::parse(CRATE, &|_: &str| None).unwrap();
    assert_eq!(
        (crate_.lods.read.levels, crate_.triangles_at(0)),
        (1, Some(12))
    );
}

const CRATE: &[u8] = include_bytes!("../../../examples/assets-demo/assets/models/crate.glb");

// ---------------------------------------------------------------------------- on a GPU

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

/// A world without terrain (the ground plane is not drawn: the counts are the models' own).
fn world() -> World {
    World::new("levels", 1)
}

/// A model of `asset` at `at` on the ground: its first change of level at 20 m, drawn to
/// 150 m; `visible` as given.
fn add(world: &mut World, name: &str, asset: &str, at: [f64; 3], visible: bool) {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components: vec![Component::Model(Model {
                lod_distances_m: Some(vec![20.0]),
                draw_distance_m: Some(150.0),
                visible,
                ..Model::of(asset)
            })],
            ..EntityDraft::default()
        })
        .unwrap();
}

/// A camera at `position` looking at `target`, 60 degrees.
fn view(position: [f64; 3], target: [f64; 3]) -> Camera {
    Camera {
        position,
        target,
        fov_y_deg: 60.0,
    }
}

fn picture(r: &mut WorldRenderer, camera: Camera) -> Picture {
    r.render(&PictureRequest {
        width: 320,
        height: 240,
        camera,
        time_s: 0.0,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

/// Triangles the view pass submits with nothing but the sky: the base every model adds to.
fn baseline(r: &mut WorldRenderer, camera: Camera) -> u64 {
    r.sync(&world(), None);
    picture(r, camera).stats.forward_triangles
}

#[test]
fn a_lone_finest_level_is_drawn_near_only_and_nothing_of_it_is_drawn_far() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let mut w = world();
    add(&mut w, "Near", ASSET, [0.0, 0.0, -10.0], true);
    add(&mut w, "Far", ASSET, [0.0, 0.0, -50.0], true);
    // Not visible: no item draws it, at any level.
    add(&mut w, "Hidden", ASSET, [5.0, 0.0, -20.0], false);
    r.provide_asset(ASSET, lone());
    let camera = view([0.0, 0.5, 0.0], [0.0, 0.5, -10.0]);
    let base = baseline(&mut r, camera);
    let problems = r.sync(&w, None);
    let p = picture(&mut r, camera);
    let m = one(&p);
    assert_eq!((m.instances, m.drawn, m.culled), (2, 2, 0), "{m:?}");
    // Near: the body, the roof's finest level and the slab (60). Far, past the change at 20 m:
    // the roof's coarse level and the slab (24): no body.
    assert_eq!(
        m.levels,
        vec![level0(1, LONE[0]), level1(1, LONE[1])],
        "{m:?}"
    );
    assert_eq!(m.own_until_m, vec![20.0, 150.0], "{m:?}");
    assert_eq!(
        p.stats.forward_triangles,
        base + LONE[0] + LONE[1] + p.stats.hlod.triangles,
        "{:?}",
        p.stats
    );
    // Said by the sync and by the picture, with what to do about it.
    let said = "Model `models/thing.glb`: `Body` has `_LOD0` only, so it is drawn at level 0 \
                and nothing of it at level 1; give it the levels it lacks (nodes named \
                `Body_LOD1`), or drop `_LOD0` from its name to draw it at every level";
    assert!(problems.iter().any(|p| p == said), "{problems:?}");
    assert!(
        p.problems.iter().any(|p| p == said),
        "said in the picture too: {:?}",
        p.problems
    );
}

/// The row of level 0.
fn level0(instances: usize, triangles: u64) -> LevelCount {
    LevelCount {
        level: 0,
        instances,
        triangles,
    }
}

/// The row of level 1.
fn level1(instances: usize, triangles: u64) -> LevelCount {
    LevelCount {
        level: 1,
        instances,
        triangles,
    }
}

/// The one model row of a picture.
fn one(p: &Picture) -> gamecraft_render::ModelStats {
    assert_eq!(p.stats.models.len(), 1, "{:?}", p.stats.models);
    p.stats.models[0].clone()
}

#[test]
fn the_far_level_of_a_cell_merges_the_coarsest_level_with_nothing_of_a_lone_finest_level() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    // Ten buildings in one cell, and one that is not visible among them.
    let mut w = world();
    for i in 0..10 {
        add(
            &mut w,
            &format!("Building {i}"),
            ASSET,
            [i as f64 * 4.0, 0.0, 4.0],
            true,
        );
    }
    add(&mut w, "Hidden", ASSET, [50.0, 0.0, 4.0], false);
    r.provide_asset(ASSET, lone());
    assert_eq!(r.hlod_builds(), 0);
    // The cell 500 m away, beyond the buildings' own end (150 m): its merged mesh draws the
    // coarsest level of each building, the roof's coarse level and the slab (24), not the
    // body; the one that is not visible adds nothing.
    let camera = view([20.0, 40.0, 500.0], [20.0, 0.0, 4.0]);
    let base = baseline(&mut r, camera);
    let problems = r.sync(&w, None);
    assert_eq!(r.hlod_builds(), 1, "one merged mesh for the cell");
    let p = picture(&mut r, camera);
    assert_eq!(
        (
            p.stats.hlod.cells,
            p.stats.hlod.drawn,
            p.stats.hlod.triangles
        ),
        (1, 1, 10 * LONE[1]),
        "{:?}",
        p.stats.hlod
    );
    assert!(
        p.stats.models.iter().all(|m| m.drawn == 0),
        "{:?}",
        p.stats.models
    );
    assert_eq!(
        p.stats.forward_triangles,
        base + 10 * LONE[1],
        "{:?}",
        p.stats
    );
    assert!(
        problems
            .iter()
            .any(|p| p.contains("`Body` has `_LOD0` only")),
        "{problems:?}"
    );
    // The work-around, a coarser twin for the body: the body is in the far level too, as the
    // file says, and nothing is said.
    r.provide_asset(ASSET, twins());
    let problems = r.sync(&w, None);
    assert!(
        !problems
            .iter()
            .any(|p| p.contains(" only, so it is drawn at level")),
        "every object has both levels: {problems:?}"
    );
    assert_eq!(r.hlod_builds(), 2, "the cell shows the new model");
    let p = picture(&mut r, camera);
    assert_eq!(p.stats.hlod.triangles, 10 * TWINS[1], "{:?}", p.stats.hlod);
    assert_eq!(
        p.stats.forward_triangles,
        base + 10 * TWINS[1],
        "{:?}",
        p.stats
    );
}
