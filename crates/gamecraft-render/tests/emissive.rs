//! A model entity's `emissive` override on a real GPU: every material of that one instance
//! glows with the given colour and strength, where the same asset on the entity beside it
//! stays as dark as its file says; and the glow stays in the far levels: the same brightness
//! at every level of detail of the model's own item and where the merged mesh of its cell
//! takes over, read at dusk from the pixels of pictures. With no terrain (the ground plane
//! only). The GPU tests skip without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`).
//! The models are built in the test: unit cubes with one dark material.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, headless_gpu};
use gamecraft_world::{Component, EntityDraft, World};
use serde_json::json;
use std::sync::{Mutex, MutexGuard, OnceLock};

const BOX: &str = "models/box.glb";
/// A dark material: 5 % grey, no light of its own.
const DARK: [f64; 4] = [0.05, 0.05, 0.05, 1.0];

/// Corner `corner` (0 to 5) of side `face` of the unit cube standing on y = 0 and centred on
/// x and z, counter-clockwise from outside.
fn corner(face: usize, corner: usize) -> [f32; 3] {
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
    p[0] -= 0.5;
    p[2] -= 0.5;
    p
}

/// A GLB of the unit cube with one material: `base` as its colour, and `emissive` as its
/// emissive colour when given (`KHR_materials_emissive_strength` 1).
fn cube_glb(base: [f64; 4], emissive: Option<[f64; 3]>) -> Vec<u8> {
    let mut bin = Vec::new();
    for face in 0..6 {
        for k in 0..6 {
            for v in corner(face, k) {
                bin.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    let mut material = json!({
        "pbrMetallicRoughness": {"baseColorFactor": base, "metallicFactor": 0.0, "roughnessFactor": 0.9},
    });
    if let Some(emissive) = emissive {
        material["emissiveFactor"] = json!(emissive);
    }
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "Box", "mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "material": 0}]}],
        "materials": [material],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": bin.len()}],
        "accessors": [{
            "bufferView": 0, "componentType": 5126, "count": 36, "type": "VEC3",
            "min": [-0.5, 0.0, -0.5], "max": [0.5, 1.0, 0.5],
        }],
    });
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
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

/// The camera: 5.5 m in front of the origin, a little above, looking at the cubes.
const CAMERA: Camera = Camera {
    position: [0.0, 1.2, 5.5],
    target: [0.0, 0.5, 0.0],
    fov_y_deg: 50.0,
};

fn picture(r: &mut WorldRenderer) -> Picture {
    r.render(&PictureRequest {
        width: 320,
        height: 240,
        camera: CAMERA,
        time_s: 0.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
}

/// Mean (r, g, b) of a square of `half` pixels around (`x`, `y`).
fn mean_around(p: &Picture, x: usize, y: usize, half: usize) -> [f64; 3] {
    let w = p.width as usize;
    let mut sum = [0.0; 3];
    let mut n = 0.0;
    for row in y - half..y + half {
        for col in x - half..x + half {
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

/// A world at midnight without terrain, with two boxes of the same dark asset: `Plain` on
/// the left and `Lit` on the right, the second with the override.
fn world(emissive: serde_json::Value) -> World {
    let mut w = World::new("glow", 1);
    w.environment.time_of_day_h = 0.0;
    for (name, x, emissive) in [("Plain", -1.5, json!(null)), ("Lit", 1.5, emissive)] {
        let mut component = json!({"type": "model", "asset": BOX});
        if !emissive.is_null() {
            component["emissive"] = emissive;
        }
        let component: Component = serde_json::from_value(component).unwrap();
        w.add_entity(EntityDraft {
            name: name.into(),
            position: [x, 0.0, 0.0],
            components: vec![component],
            ..EntityDraft::default()
        })
        .unwrap();
    }
    w
}

#[test]
fn an_entity_with_an_emissive_override_glows_where_the_same_asset_stays_dark() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    r.provide_asset(BOX, cube_glb(DARK, None));
    // Where the cubes land in the picture: left and right of the centre, at its height.
    let (left, right) = ((90, 120), (230, 120));
    let glow = json!({"color": [1.0, 0.5, 0.25], "strength": 30.0});
    assert_eq!(r.sync(&world(glow.clone()), None), Vec::<String>::new());
    let p = picture(&mut r);
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    // The override is its own item: two rows of the one asset.
    assert_eq!(
        p.stats.models.iter().filter(|m| m.asset == BOX).count(),
        2,
        "{:?}",
        p.stats.models
    );
    let (dark, lit) = (
        mean_around(&p, left.0, left.1, 10),
        mean_around(&p, right.0, right.1, 10),
    );
    assert!(
        luma(lit) > 4.0 * luma(dark) + 60.0,
        "the lit cube {lit:?} against the plain one {dark:?}"
    );
    // Nothing in the file's material to begin with: without the override the cube that glowed
    // is dark again, a third of its glow at most.
    assert_eq!(r.sync(&world(json!(null)), None), Vec::<String>::new());
    let p = picture(&mut r);
    let b = mean_around(&p, right.0, right.1, 10);
    assert!(
        luma(b) * 3.0 < luma(lit),
        "no glow of its own: {b:?}, where it glowed {lit:?}"
    );
}

// ------------------------------------------------------------- the far levels keep the glow

/// The vertices of the unit cube with every face split into four triangles from its centre
/// (24 triangles, 72 vertices): the finest level, the same outline as the plain cube.
fn split_cube() -> Vec<[f32; 3]> {
    let mut out = Vec::new();
    for face in 0..6 {
        let corners = [
            corner(face, 0),
            corner(face, 1),
            corner(face, 2),
            corner(face, 3),
        ];
        let mut centre = [0.0; 3];
        for v in corners {
            for k in 0..3 {
                centre[k] += v[k] / 4.0;
            }
        }
        for i in 0..4 {
            out.extend([centre, corners[i], corners[(i + 1) % 4]]);
        }
    }
    out
}

/// A GLB of one dark material and three levels of detail of the unit cube, named Unity
/// style: `Box_LOD0` every face split (24 triangles), `Box_LOD1` the plain cube (12) and
/// `Box_LOD2` its +Z face alone (2), a stand-in for the cube seen from the south.
fn levels_glb() -> Vec<u8> {
    let plain: Vec<[f32; 3]> = (0..6)
        .flat_map(|f| (0..6).map(move |k| corner(f, k)))
        .collect();
    let quad: Vec<[f32; 3]> = [(5, 0), (5, 1), (5, 2), (5, 0), (5, 2), (5, 3)]
        .into_iter()
        .map(|(f, k)| corner(f, k))
        .collect();
    let meshes = [split_cube(), plain, quad];
    let mut bin = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    for mesh in &meshes {
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        let offset = bin.len();
        for v in mesh {
            for k in 0..3 {
                lo[k] = lo[k].min(v[k]);
                hi[k] = hi[k].max(v[k]);
                bin.extend_from_slice(&v[k].to_le_bytes());
            }
        }
        views.push(json!({"buffer": 0, "byteOffset": offset, "byteLength": bin.len() - offset}));
        accessors.push(json!({
            "bufferView": views.len() - 1, "componentType": 5126, "count": mesh.len(),
            "type": "VEC3", "min": lo, "max": hi,
        }));
    }
    let meshes: Vec<serde_json::Value> = (0..3)
        .map(|i| json!({"primitives": [{"attributes": {"POSITION": i}, "material": 0}]}))
        .collect();
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0, 1, 2]}],
        "nodes": [
            {"name": "Box_LOD0", "mesh": 0},
            {"name": "Box_LOD1", "mesh": 1},
            {"name": "Box_LOD2", "mesh": 2},
        ],
        "meshes": meshes,
        "materials": [{
            "pbrMetallicRoughness": {"baseColorFactor": DARK, "metallicFactor": 0.0, "roughnessFactor": 0.9},
        }],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": views,
        "accessors": accessors,
    });
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// The dusk of the example world's midsummer day at its latitude: the sun 2.5 degrees over
/// the horizon in the north-west.
const DUSK_H: f64 = 19.75;

/// The side of the cube of the far world, metres.
const FAR_CUBE_M: f64 = 60.0;

/// Where the cube of the far world has its origin: the centre of the 128 m cell it lies in,
/// so that the whole cube is one cell's.
const FAR_CUBE_AT: [f64; 3] = [64.0, 0.0, 64.0];

/// A world at dusk with one entity: the cube of three levels, 60 m (its distances are its
/// component's, in metres whatever its size), with the override, switched at 50 and 100 m and
/// drawn to 200 m by its own item (so the merged mesh of its cell takes over at the 300 m
/// minimum). The distances are read to the item's cell, by its origin, 30 m and more behind
/// its south face. The cube is as large as it is so that its face is a measurable piece of a
/// picture from beyond that take-over: a view's field scales every distance of detail
/// (`decisions.md`, 2026-12-06), so a lens no longer brings the merged mesh nearer, and past
/// 300 m a metre of it is at most 0.7 % of the picture's height.
fn far_world(glow: serde_json::Value) -> World {
    let mut w = World::new("glow", 1);
    w.environment.time_of_day_h = DUSK_H;
    w.add_entity(EntityDraft {
        name: "Lit".into(),
        position: FAR_CUBE_AT,
        scale: gamecraft_world::Scale::uniform(FAR_CUBE_M),
        components: vec![
            serde_json::from_value(json!({
                "type": "model", "asset": LEVELS, "lod_distances_m": [50.0, 100.0],
                "draw_distance_m": 200.0, "emissive": glow,
            }))
            .unwrap(),
        ],
        ..EntityDraft::default()
    })
    .unwrap();
    w
}

const LEVELS: &str = "models/levels.glb";

/// A picture from `distance` metres south of the cube's south face (its box's nearest point
/// to the eye), face-on, with a vertical field of view of `fov` degrees.
fn from(distance: f64, fov: f64) -> PictureRequest {
    let half = FAR_CUBE_M / 2.0;
    let [x, _, z] = FAR_CUBE_AT;
    let (middle, south) = ([x, half, z + half], [x, half, z + FAR_CUBE_M]);
    PictureRequest {
        width: 320,
        height: 240,
        camera: Camera {
            position: [middle[0], middle[1], south[2] + distance],
            target: south,
            fov_y_deg: fov,
        },
        time_s: 0.0,
        exposure: None,
        shadow_filter: None,
    }
}

/// The focal length of a picture 240 pixels high with a vertical field of view of `fov`
/// degrees.
fn focal(fov: f64) -> f64 {
    120.0 / (fov / 2.0).to_radians().tan()
}

#[test]
fn the_glow_stays_through_the_levels_and_in_the_merged_mesh_of_the_cell() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    r.provide_asset(LEVELS, levels_glb());
    let glow = json!({"color": [1.0, 0.5, 0.25], "strength": 3.0});
    assert_eq!(r.sync(&far_world(glow.clone()), None), Vec::<String>::new());
    // One variant of the asset's one material glows in the far levels.
    assert_eq!(r.glow_material_count(), 1, "one override: one variant");
    // Level 0 at 9 m, level 1 at 75 m, level 2 at 150 m (35, 85 and 144 m of the reference
    // view, read to the item's cell): the face is 60 m, so its height in pixels is
    // 60 / distance * f; the merged mesh at 360 m, past its take-over, in the reference
    // view's field of 60 degrees (a narrower field would draw the cell's own items as near as
    // it magnifies).
    let mut means = Vec::new();
    for (distance, fov, level) in [(9.0, 50.0, 0), (75.0, 50.0, 1), (150.0, 50.0, 2)] {
        let p = r.render(&from(distance, fov)).unwrap();
        assert!(p.problems.is_empty(), "{:?}", p.problems);
        let drawn: Vec<(usize, usize)> = p.stats.models[0]
            .levels
            .iter()
            .filter(|l| l.instances > 0)
            .map(|l| (l.level, l.instances))
            .collect();
        assert_eq!(
            drawn,
            vec![(level, 1)],
            "from {distance} m: {:?}",
            p.stats.models
        );
        let half = ((FAR_CUBE_M / 2.0 / distance * focal(fov) / 4.0) as usize).min(60);
        let m = mean_around(&p, 160, 120, half);
        println!("level {level} from {distance} m: mean {m:?}");
        means.push(luma(m));
    }
    let p = r.render(&from(360.0, 60.0)).unwrap();
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    assert_eq!(
        p.stats.models[0].drawn, 0,
        "the own item ended: {:?}",
        p.stats.models
    );
    assert_eq!(
        p.stats.hlod.drawn, 1,
        "the merged mesh shows: {:?}",
        p.stats.hlod
    );
    let m = mean_around(&p, 160, 120, 6);
    println!("merged from 360 m: mean {m:?}");
    means.push(luma(m));
    // The band: the same material at the same exposure (the exposure is metered from the
    // environment, not from the frame), so the face's centre has the same radiance at every
    // distance. What differs is the bloom, which spreads a small face's light over its rim,
    // and the filter at its edges. Measured within 1.3 % (luma 187.9, 187.6, 187.0 and 185.5
    // of 255); the band is a quarter either way for another renderer's bloom and filter, and
    // it is tight where it matters: the dark material is 115 at the same exposure, a third
    // below.
    let finest = means[0];
    for (what, m) in ["level 1", "level 2", "merged"].iter().zip(&means[1..]) {
        assert!(
            *m > 0.75 * finest && *m < 1.25 * finest,
            "{what}: luma {m} against the finest level's {finest}"
        );
    }
    // Without the override the same cube does not glow: its face is the dusk's grey (the
    // exposure is metered from the environment, so it is no black), neutral where the glow is
    // warm, and darker; and no variant is kept.
    assert_eq!(r.sync(&far_world(json!(null)), None), Vec::<String>::new());
    assert_eq!(r.glow_material_count(), 0, "nothing glows: no variant");
    let p = r.render(&from(9.0, 50.0)).unwrap();
    let dark = mean_around(&p, 160, 120, 17);
    println!("dark from 9 m: {dark:?}");
    assert!(
        luma(dark) * 1.4 < finest,
        "no glow of its own: {dark:?} against {finest}"
    );
    // (The dusk's sky is warm, so the grey face is a little warm: measured r - b = 15
    // against the glow's 46.)
    assert!(
        dark[0] - dark[2] < 30.0,
        "the dark face is the dusk's grey, not warm: {dark:?}"
    );
    // The override back on: the cell is merged again with a glowing part, and the variant is
    // asked for again.
    assert_eq!(r.sync(&far_world(glow), None), Vec::<String>::new());
    assert_eq!(r.glow_material_count(), 1);
    let p = r.render(&from(360.0, 60.0)).unwrap();
    assert!(luma(mean_around(&p, 160, 120, 6)) > 0.75 * finest);
}
