//! The top round in a picture (`docs/design/clips.md`, *The top round*): a model whose
//! magazine carries the plain top round (the cartridge) and a variant node per round of the
//! catalog (`round_top.ball`, `round_top.tracer`: the projectile's tip in the round's
//! colour). What is drawn follows the round the simulation feeds next, through the nodes
//! `Sim::out_nodes` says are out: before the first shot the ball round's tip, after it the
//! tracer's, and with an empty magazine neither, nor the cartridge. The numbers, not "it is
//! drawn": the colour at the tip's place in each still, by a camera 25 cm from the tip. The
//! model is built in the test (a few cubes in a GLB); there is no body in the picture.
//!
//! The stills are `out/top-round-before.png`, `out/top-round-after.png` and
//! `out/top-round-empty.png`. The test skips with one printed line when `headless_gpu()` finds
//! no adapter, and fails instead when `GAMECRAFT_REQUIRE_GPU=1`.

// Integration tests are compiled as their own crate, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them. Picture statistics are not part of the deterministic core.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_sim::Sim;
use gamecraft_world::{
    Ammo, Component, EntityDraft, EntityId, Model, ModelBounds, NodeBounds, NodePart, World,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// One test at a time on the GPU: renderers are large and stills share the device.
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

const ASSET: &str = "models/top-round.glb";
const W: usize = 480;
const H: usize = 360;

/// Where the weapon stands and where its top round's tip is, in the world: the model's origin
/// is the weapon's, the cartridge 1 cm above it and its tip 2 cm ahead of the origin.
const AT: [f64; 3] = [0.0, 1.0, 0.0];
const BODY: [f64; 3] = [0.0, 0.01, -0.01];
const TIP: [f64; 3] = [0.0, 0.012, 0.03];

/// The corners of a unit cube (0 to 1 on each axis) as 12 triangles, wound counter-clockwise
/// as seen from outside, with the normal of their face.
fn cube() -> Vec<[f32; 3]> {
    // Per face: a corner, the two edges from it, and the outward normal (their cross product).
    type Face = ([f32; 3], [f32; 3], [f32; 3], [f32; 3]);
    #[rustfmt::skip]
    let faces: [Face; 6] = [
        ([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]),
        ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        ([0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]),
        ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ([0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
        ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
    ];
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    for (corner, u, v, n) in faces {
        let add = |a: [f32; 3], b: [f32; 3]| [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
        let corners = [
            corner,
            add(corner, u),
            add(add(corner, u), v),
            add(corner, v),
        ];
        for i in [0, 1, 2, 0, 2, 3] {
            positions.push(corners[i]);
            normals.push(n);
        }
    }
    let mut out = positions;
    out.extend(normals);
    out
}

/// The model: a magazine (grey) under the weapon's origin, the cartridge of the top round
/// (brass) above it, and a variant per round for the projectile: `round_top.ball` (a copper
/// tip) and `round_top.tracer` (a green tip) at the same place.
fn glb() -> Vec<u8> {
    let (positions, normals) = {
        let all = cube();
        let half = all.len() / 2;
        (all[..half].to_vec(), all[half..].to_vec())
    };
    let mut bin = Vec::new();
    let mut views: Vec<Value> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();
    fn add_buffer(
        bin: &mut Vec<u8>,
        views: &mut Vec<Value>,
        accessors: &mut Vec<Value>,
        data: &[[f32; 3]],
    ) -> usize {
        let offset = bin.len();
        let [mut lo, mut hi] = [[f32::MAX; 3], [f32::MIN; 3]];
        for p in data {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
                bin.extend_from_slice(&p[k].to_le_bytes());
            }
        }
        views.push(json!({"buffer": 0, "byteOffset": offset, "byteLength": bin.len() - offset}));
        accessors.push(json!({
            "bufferView": views.len() - 1, "componentType": 5126, "count": data.len(), "type": "VEC3",
            "min": lo, "max": hi
        }));
        accessors.len() - 1
    }
    let positions_at = add_buffer(&mut bin, &mut views, &mut accessors, &positions);
    let normals_at = add_buffer(&mut bin, &mut views, &mut accessors, &normals);
    let materials: Vec<Value> = [
        [0.35, 0.35, 0.37, 1.0],
        [0.72, 0.55, 0.2, 1.0],
        [0.85, 0.25, 0.08, 1.0],
        [0.1, 0.75, 0.1, 1.0],
    ]
    .iter()
    .map(|c| json!({"pbrMetallicRoughness": {"baseColorFactor": c, "metallicFactor": 0.0, "roughnessFactor": 0.6}}))
    .collect();
    // One mesh per material.
    let meshes: Vec<Value> = (0..materials.len())
        .map(|m| {
            json!({"primitives": [{
                "attributes": {"POSITION": positions_at, "NORMAL": normals_at},
                "material": m,
            }]})
        })
        .collect();
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [
            {"name": "weapon", "children": [1, 2, 3, 4]},
            {"name": "magazine", "mesh": 0, "translation": [-0.015, -0.09, -0.05],
             "scale": [0.03, 0.09, 0.05]},
            {"name": "round_top", "mesh": 1, "translation": [-0.005, 0.005, -0.04],
             "scale": [0.01, 0.01, 0.05]},
            {"name": "round_top.ball", "mesh": 2, "translation": [-0.005, 0.007, 0.02],
             "scale": [0.01, 0.01, 0.02]},
            {"name": "round_top.tracer", "mesh": 3, "translation": [-0.005, 0.007, 0.02],
             "scale": [0.01, 0.01, 0.02]},
        ],
        "meshes": meshes,
        "materials": materials,
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": views,
        "accessors": accessors,
    });
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// The two rounds of the catalog, as the simulation reads them.
fn catalog() -> Vec<Ammo> {
    let round = |id: &str, tip: [f64; 3]| {
        serde_json::from_value(json!({
            "id": id, "name": format!("a {id} round"), "calibre": "standard",
            "muzzle_velocity_mps": 800.0, "mass_kg": 0.01, "ballistic_coefficient": 200.0,
            "tip_color": tip
        }))
        .unwrap()
    };
    vec![
        round("ball", [0.85, 0.25, 0.08]),
        round("tracer", [0.1, 0.75, 0.1]),
    ]
}

/// The world: the weapon on a stand at `AT`, a launcher of two rounds (a ball, then a
/// tracer), the model measured as the host measures it (its nodes, by base name, with their
/// boxes), and the catalog handed over.
fn world() -> World {
    let mut w = World::new("top-round", 1);
    w.environment.wind_speed_mps = 0.0;
    w.environment.cloud_cover = 0.0;
    w.set_ammo_catalog(catalog());
    let part = |position: [f64; 3], half: [f64; 3]| NodePart {
        position,
        rotation: [0.0, 0.0, 0.0, 1.0],
        bounds: Some(NodeBounds {
            min: [
                position[0] - half[0],
                position[1] - half[1],
                position[2] - half[2],
            ],
            max: [
                position[0] + half[0],
                position[1] + half[1],
                position[2] + half[2],
            ],
        }),
    };
    w.set_model_nodes(
        [(
            ASSET.to_string(),
            [
                (
                    "magazine".to_string(),
                    part([-0.015, -0.09, -0.05], [0.015, 0.045, 0.025]),
                ),
                ("round_top".to_string(), part(BODY, [0.005, 0.005, 0.025])),
                (
                    "round_top.ball".to_string(),
                    part(TIP, [0.005, 0.005, 0.01]),
                ),
                (
                    "round_top.tracer".to_string(),
                    part(TIP, [0.005, 0.005, 0.01]),
                ),
            ]
            .into(),
        )]
        .into(),
    );
    w.set_model_bounds(
        [(
            ASSET.to_string(),
            ModelBounds {
                min: [-0.03, -0.135, -0.075],
                max: [0.0, 0.017, 0.04],
            },
        )]
        .into(),
    );
    w.add_entity(EntityDraft {
        name: "Example weapon".into(),
        position: AT,
        components: vec![
            Component::Model(Model::of(ASSET)),
            Component::Launcher(
                serde_json::from_value(json!({
                    "rate_s": 0.1, "magazine": 2, "reload_s": 1.5, "dispersion_mrad": 0,
                    "loadout": [{"ammo": "ball", "n": 1}, {"ammo": "tracer", "n": 1}]
                }))
                .unwrap(),
            ),
        ],
        ..EntityDraft::default()
    })
    .unwrap();
    w
}

/// 25 cm from the weapon's right side, at the height of the top round, looking at the tip.
fn camera() -> Camera {
    Camera {
        position: [AT[0] + 0.25, AT[1] + 0.01, AT[2] + 0.03],
        target: [AT[0], AT[1] + 0.01, AT[2] + 0.03],
        fov_y_deg: 40.0,
    }
}

fn picture(r: &mut WorldRenderer, camera: Camera) -> Picture {
    r.render(&PictureRequest {
        width: W as u32,
        height: H as u32,
        camera,
        time_s: 1.0,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

/// The pixel of `point` in the world, and the mean colour of the 3 x 3 pixels there.
fn colour_at(p: &Picture, camera: &Camera, point: [f64; 3]) -> (usize, usize, [f64; 3]) {
    let [x, y] = camera
        .project(point, W as f64 / H as f64)
        .expect("in front");
    let (cx, cy) = (
        ((x + 1.0) * 0.5 * W as f64).round() as i64,
        ((1.0 - y) * 0.5 * H as f64).round() as i64,
    );
    let mut sum = [0.0; 3];
    let mut n = 0.0;
    for row in cy - 1..=cy + 1 {
        for col in cx - 1..=cx + 1 {
            let (col, row) = (col.clamp(0, W as i64 - 1), row.clamp(0, H as i64 - 1));
            let i = ((row as usize) * W + col as usize) * 4;
            for k in 0..3 {
                sum[k] += f64::from(p.rgba[i + k]);
            }
            n += 1.0;
        }
    }
    (cx as usize, cy as usize, sum.map(|s| s / n))
}

fn save(name: &str, p: &Picture) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out"),
        std::path::PathBuf::from,
    );
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

/// How red a colour is over its green, and how green over its red: what tells the ball
/// round's copper tip from the tracer's green one.
fn red_over_green(c: [f64; 3]) -> f64 {
    c[0] - c[1]
}

#[test]
fn the_top_round_shows_the_next_round_in_the_picture() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.provide_asset(ASSET, glb());
    let w = world();
    let id = w
        .entities()
        .find(|e| e.launcher().is_some())
        .map(|e| e.id)
        .expect("the weapon");
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    let camera = camera();
    let world_point = |p: [f64; 3]| [AT[0] + p[0], AT[1] + p[1], AT[2] + p[2]];
    let tip = world_point(TIP);
    let body = world_point(BODY);

    let mut sim = Sim::new(w).unwrap();
    let out = |sim: &Sim| -> BTreeSet<String> {
        sim.out_nodes()
            .get(&id)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .collect()
    };
    // What the simulation says, and the picture with it.
    let show = |r: &mut WorldRenderer, sim: &Sim| -> Picture {
        let out = sim.out_nodes();
        r.set_out_nodes(
            out.iter()
                .map(|(id, nodes)| (*id, nodes.clone()))
                .collect::<BTreeMap<EntityId, Vec<String>>>(),
        );
        picture(r, camera)
    };

    // Before: the ball round is next. The tracer's variant is out, the ball's tip shows.
    assert_eq!(out(&sim), BTreeSet::from(["round_top.tracer".to_string()]));
    let before = show(&mut r, &sim);
    save("top-round-before.png", &before);
    let (_, _, tip_before) = colour_at(&before, &camera, tip);
    let (_, _, body_before) = colour_at(&before, &camera, body);

    // After one shot: the tracer is next. The ball's variant is out, the tracer's tip shows.
    sim.fire(id, Some(0.0), Some(0.0)).unwrap();
    sim.step(6);
    assert_eq!(sim.next_round(id), Some("tracer"));
    assert_eq!(out(&sim), BTreeSet::from(["round_top.ball".to_string()]));
    let after = show(&mut r, &sim);
    save("top-round-after.png", &after);
    let (_, _, tip_after) = colour_at(&after, &camera, tip);
    let (_, _, body_after) = colour_at(&after, &camera, body);

    // The magazine is empty: no tip and no cartridge: what is behind them shows.
    sim.fire(id, Some(0.0), Some(0.0)).unwrap();
    sim.step(6);
    assert_eq!(sim.next_round(id), None);
    assert_eq!(
        out(&sim),
        BTreeSet::from([
            "round_top".to_string(),
            "round_top.ball".to_string(),
            "round_top.tracer".to_string()
        ])
    );
    let empty = show(&mut r, &sim);
    save("top-round-empty.png", &empty);
    let (x, y, tip_empty) = colour_at(&empty, &camera, tip);
    let (_, _, body_empty) = colour_at(&empty, &camera, body);
    println!(
        "tip at ({x}, {y}): before {tip_before:?}, after {tip_after:?}, empty {tip_empty:?}; \
         cartridge: before {body_before:?}, after {body_after:?}, empty {body_empty:?}"
    );

    // The tip is the ball round's before (copper: far more red than green), the tracer's
    // after (green over red), and the tip changed where the cartridge did not.
    assert!(
        red_over_green(tip_before) > 40.0,
        "the ball round's tip shows before: {tip_before:?}"
    );
    assert!(
        red_over_green(tip_after) < -30.0,
        "the tracer's tip shows after: {tip_after:?}"
    );
    // (Brass under a clear sky: red and green both well over blue.)
    assert!(
        (body_before[0] - body_after[0]).abs() < 12.0
            && (body_before[1] - body_after[1]).abs() < 12.0
            && body_before[0] - body_before[2] > 30.0
            && body_before[1] - body_before[2] > 20.0,
        "the cartridge is the same brass round in both: {body_before:?} {body_after:?}"
    );
    // Empty: neither the tip nor the cartridge; the two differ from what was there, and
    // agree with each other (the same background: the sky behind the weapon).
    assert!(
        (tip_empty[0] - tip_before[0]).abs() > 40.0 || (tip_empty[1] - tip_after[1]).abs() > 40.0,
        "no tip when the magazine is empty: {tip_empty:?}"
    );
    assert!(
        (body_empty[0] - body_before[0]).abs() > 30.0,
        "no cartridge when the magazine is empty: {body_empty:?} against {body_before:?}"
    );
    assert!(
        (tip_empty[0] - body_empty[0]).abs() < 25.0 && (tip_empty[1] - body_empty[1]).abs() < 25.0,
        "the same background where the round was: {tip_empty:?} {body_empty:?}"
    );
}
