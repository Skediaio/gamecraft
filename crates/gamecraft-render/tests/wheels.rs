//! The wheels of a vehicle on a real GPU (`docs/design/physics.md`, *Vehicles*, *Wheels
//! drawn*): a vehicle without a model draws each wheel of its component as a wheel at the
//! place the simulation says, turned by its steer and spun by its rolling, between syncs
//! (nothing is rebuilt); a vehicle with a model that has the nodes `wheel_<i>` and `hub_<i>`
//! draws those where the wheels are, and at rest exactly where the file has them. The
//! pictures are written to `out/render-wheels*.png`. The GPU tests skip without an adapter
//! (and fail with `GAMECRAFT_REQUIRE_GPU=1`). The frames are tested without a GPU in
//! `src/wheels.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    dead_code
)]

use gamecraft_render::{
    Camera, Picture, PictureRequest, WheelPose, WorldRenderer, encode_png, headless_gpu, mesh,
};
mod common;

use gamecraft_world::{Component, EntityDraft, EntityId, Model, Terrain, TerrainSource, World};
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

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

fn flat() -> (World, gamecraft_world::HeightField) {
    let mut world = World::new("yard", 1);
    let terrain = Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 14.0;
    (world, hf)
}

/// The car's body: narrow enough that its wheels are seen whole from its side.
const BODY: [f64; 3] = [2.0, 0.8, 4.0];
/// Where each wheel hangs in the entity's frame: front left, front right, rear left, rear
/// right (the car faces -z). The car stands so that they touch the ground.
const WHEEL_XZ: [[f64; 2]; 4] = [[1.25, -1.3], [-1.25, -1.3], [1.25, 1.3], [-1.25, 1.3]];
const RADIUS: f64 = 0.35;
const SUSPENSION: f64 = 0.3;
const CAR_AT: [f64; 3] = [0.0, RADIUS + SUSPENSION, 0.0];

fn car(vehicle: bool, model: Option<&str>) -> World {
    let (mut world, _hf) = flat();
    let mut components: Vec<Component> = Vec::new();
    match model {
        Some(path) => components.push(Component::Model(Model::of(path))),
        None => components.push(
            serde_json::from_value(serde_json::json!({
                "type": "shape", "kind": "box", "size": BODY, "color": [0.05, 0.1, 0.6]
            }))
            .unwrap(),
        ),
    }
    if vehicle {
        components.push(serde_json::from_value(serde_json::json!({"type": "body"})).unwrap());
        components.push(
            serde_json::from_value(serde_json::json!({
                "type": "vehicle",
                "wheels": WHEEL_XZ.iter().map(|[x, z]| serde_json::json!({
                    "position": [*x, 0.0, *z], "radius_m": RADIUS, "suspension_m": SUSPENSION
                })).collect::<Vec<_>>()
            }))
            .unwrap(),
        );
    }
    world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: CAR_AT,
            components,
            ..EntityDraft::default()
        })
        .unwrap();
    world.validate().unwrap();
    world
}

/// The world centre of wheel `index` when the simulation says `pose` of it (else at rest).
fn wheel_centre(index: usize, pose: Option<WheelPose>) -> [f64; 3] {
    let [x, z] = WHEEL_XZ[index];
    let suspension = pose.map_or(SUSPENSION, |p| p.suspension_m);
    [CAR_AT[0] + x, CAR_AT[1] - suspension, CAR_AT[2] + z]
}

fn picture(r: &mut WorldRenderer, camera: Camera) -> Picture {
    r.render(&PictureRequest {
        width: 480,
        height: 320,
        camera,
        time_s: 0.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
}

/// Writes a picture to `out/` at the workspace root, or to `GAMECRAFT_OUT_DIR` when set.
fn save(name: &str, p: &Picture) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out"),
        std::path::PathBuf::from,
    );
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(name),
        encode_png(&p.rgba, p.width, p.height).unwrap(),
    )
    .unwrap();
}

/// In front of the car and to its left (its +x side), low: both left wheels seen whole.
const CAMERA: Camera = Camera {
    position: [6.0, 1.6, -7.0],
    target: [0.0, 0.6, 0.0],
    fov_y_deg: 50.0,
};
/// Close by the front left wheel, straight out of its face (along the axle): what shows
/// its rolling fills the picture.
const CLOSE: Camera = Camera {
    position: [3.65, 0.5, -1.3],
    target: [1.25, 0.35, -1.3],
    fov_y_deg: 50.0,
};

/// Where `point` is in a picture taken with `camera`, in pixels.
fn pixel_of(p: &Picture, camera: &Camera, point: [f64; 3]) -> (i64, i64) {
    let aspect = f64::from(p.width) / f64::from(p.height);
    let [x, y] = camera.project(point, aspect).expect("the point is in view");
    (
        ((x * 0.5 + 0.5) * f64::from(p.width)) as i64,
        ((0.5 - y * 0.5) * f64::from(p.height)) as i64,
    )
}

fn pixel(p: &Picture, at: (i64, i64)) -> [u8; 4] {
    let w = i64::from(p.width);
    let i = ((at.1 * w + at.0) * 4) as usize;
    p.rgba.get(i..i + 4).unwrap_or(&[0; 4]).try_into().unwrap()
}

fn is_metal(px: [u8; 4]) -> bool {
    // The metal of the hub and the spokes, in shade under the body: a blue-grey darker than
    // the sky (the grass of the ground has green for its greatest channel).
    let [r, g, b, _] = px.map(f64::from);
    b >= g && g >= r - 5.0 && r > 35.0 && r < 235.0 && b - r < 60.0
}

fn is_dark(px: [u8; 4]) -> bool {
    px[0].max(px[1]).max(px[2]) < 70
}

/// How many pixels differ by more than 12 on a channel between two pictures, within a
/// square of `half` pixels round `at`.
fn changed_near(a: &Picture, b: &Picture, at: (i64, i64), half: i64) -> usize {
    let w = i64::from(a.width);
    let mut n = 0;
    for dy in -half..=half {
        for dx in -half..=half {
            let (x, y) = (at.0 + dx, at.1 + dy);
            if x < 0 || y < 0 || x >= w || y >= i64::from(a.height) {
                continue;
            }
            let i = ((y * w + x) * 4) as usize;
            if (0..4).any(|k| a.rgba[i + k].abs_diff(b.rgba[i + k]) > 12) {
                n += 1;
            }
        }
    }
    n
}

/// A wheel of the car in `world`, as the document has it.
fn rest_wheel(world: &World, index: usize) -> gamecraft_world::Wheel {
    world.entity(EntityId(1)).unwrap().vehicle().unwrap().wheels[index]
}

fn poses(front: WheelPose, rear: WheelPose) -> BTreeMap<EntityId, Vec<WheelPose>> {
    BTreeMap::from([(EntityId(1), vec![front, front, rear, rear])])
}

#[test]
fn a_vehicle_s_wheels_are_drawn_as_cylinders_that_steer_spin_and_spring_without_a_rebuild() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let hf = car(false, None).terrain.as_ref().unwrap().build().unwrap();
    // Without the vehicle: the body alone.
    let bare = car(false, None);
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    let body = picture(&mut r, CAMERA);
    let front_left = wheel_centre(0, None);
    let rear_left = wheel_centre(2, None);
    let fl = pixel_of(&body, &CAMERA, front_left);
    let rl = pixel_of(&body, &CAMERA, rear_left);
    assert!(
        !is_metal(pixel(&body, fl)) && !is_metal(pixel(&body, rl)),
        "no hub without the vehicle"
    );

    // With it: a wheel at each corner, at rest. The triangles four wheels add: a tyre and
    // what shows its rolling each ([`mesh::wheel`]).
    let world = car(true, None);
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    let straight = picture(&mut r, CAMERA);
    save("render-wheels.png", &straight);
    assert_eq!(
        straight.stats.forward_triangles - body.stats.forward_triangles,
        4 * (mesh::wheel().tyre.triangle_count() + mesh::wheel().spokes.triangle_count()) as u64,
        "the triangles the wheels add"
    );
    // Close by the front left wheel: its hub at the centre, the tyre's ring round it, above
    // and below and on both sides.
    let close = picture(&mut r, CLOSE);
    save("render-wheels-close.png", &close);
    let hub = pixel_of(&close, &CLOSE, front_left);
    assert!(
        is_metal(pixel(&close, hub)),
        "the hub: {:?}",
        pixel(&close, hub)
    );
    let bare_close = {
        assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
        let p = picture(&mut r, CLOSE);
        assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
        p
    };
    assert!(
        !is_metal(pixel(&bare_close, hub)),
        "no hub without the vehicle, close by: {:?}",
        pixel(&bare_close, hub)
    );
    for (dx, dy, dz) in [
        (0.0, 0.85, 0.0),
        (0.0, -0.85, 0.0),
        (0.0, 0.0, 0.85),
        (0.0, 0.0, -0.85),
    ] {
        let on_ring = [
            front_left[0] + dx * RADIUS,
            front_left[1] + dy * RADIUS,
            front_left[2] + dz * RADIUS,
        ];
        let at = pixel_of(&close, &CLOSE, on_ring);
        assert!(
            is_dark(pixel(&close, at)),
            "the tyre at {on_ring:?}: {:?}",
            pixel(&close, at)
        );
    }
    let straight_close = picture(&mut r, CLOSE);
    let builds = r.rebuild_count();

    // The simulation: the front wheels steer 35 degrees to the left. Nothing is rebuilt,
    // and the wheels follow: round the front left wheel the picture changed, and round the
    // rear left one it did not.
    let rest = WheelPose {
        suspension_m: SUSPENSION,
        steer_deg: 0.0,
        spin_deg: 0.0,
    };
    let steered = WheelPose {
        steer_deg: 35.0,
        ..rest
    };
    r.set_wheels(poses(steered, rest));
    let turned = picture(&mut r, CAMERA);
    save("render-wheels-steered.png", &turned);
    assert_eq!(
        r.rebuild_count(),
        builds,
        "a pose of a wheel is not a rebuild"
    );
    assert_eq!(r.wheel_poses(), &poses(steered, rest));
    assert!(
        changed_near(&straight, &turned, fl, 45) > 150,
        "a steered wheel looks different"
    );
    assert!(
        changed_near(&straight, &turned, rl, 45) <= 60,
        "the rear wheels stayed"
    );

    // A spring stretched a metre: the wheel hangs 0.7 m lower, under the ground. Where its
    // hub was, the ground is as without the vehicle, and round the place it was the picture
    // changed; the front wheels, at rest, did not move.
    let stretched = WheelPose {
        suspension_m: 1.0,
        ..rest
    };
    r.set_wheels(poses(rest, stretched));
    let sunk = picture(&mut r, CAMERA);
    assert!(
        changed_near(&straight, &sunk, fl, 45) <= 60,
        "the front wheels stayed"
    );
    assert!(
        changed_near(&straight, &sunk, rl, 45) > 100,
        "the rear wheel sank"
    );
    let (now, was) = (pixel(&sunk, rl), pixel(&body, rl));
    assert!(
        (0..3).all(|k| now[k].abs_diff(was[k]) <= 6),
        "where the hub was the ground: {now:?} vs {was:?}"
    );

    // The rolling, close by: a turn of one spoke's share (72 degrees) shows the same wheel,
    // half a share (36) the spokes between.
    let spin = |spin_deg| WheelPose { spin_deg, ..rest };
    r.set_wheels(poses(spin(72.0), rest));
    let around = picture(&mut r, CLOSE);
    let same = changed_near(&straight_close, &around, hub, 50);
    r.set_wheels(poses(spin(36.0), rest));
    let between = picture(&mut r, CLOSE);
    save("render-wheels-rolled.png", &between);
    let half = changed_near(&straight_close, &between, hub, 50);
    assert!(
        same * 3 < half,
        "a spoke's share: {same} pixels, half a share: {half}"
    );
    assert!(half > 150, "the spokes turned: {half}");
    assert_eq!(r.rebuild_count(), builds, "nor a spin is a rebuild");

    // Said nothing any more: as the document has them, to the pixel.
    r.set_wheels(BTreeMap::new());
    let again = picture(&mut r, CAMERA);
    assert_eq!(changed_near(&straight, &again, fl, 45), 0);
    assert_eq!(changed_near(&straight, &again, rl, 45), 0);
}

/// A GLB of centred cubes with three materials: a grey body, red wheels, blue hubs. Each
/// node is `(name, centre of the cube, size, material)`; one mesh per material.
fn car_glb(nodes: &[(&str, [f64; 3], [f64; 3], usize)]) -> Vec<u8> {
    let cube = mesh::unit_box();
    let mut bin: Vec<u8> = Vec::new();
    // The unit box stands on the origin: moved down half a metre, its centre is the origin.
    for p in cube.positions {
        for v in [p[0], p[1] - 0.5, p[2]] {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let count = (bin.len() / 12) as u64;
    let nodes: Vec<serde_json::Value> = nodes
        .iter()
        .map(|(name, c, s, material)| {
            serde_json::json!({ "name": name, "mesh": material, "translation": c, "scale": s })
        })
        .collect();
    let mut doc = serde_json::json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": (0..nodes.len()).collect::<Vec<usize>>()}],
        "nodes": nodes,
        "meshes": (0..3).map(|m| serde_json::json!({
            "primitives": [{"attributes": {"POSITION": 0}, "material": m}]
        })).collect::<Vec<_>>(),
        "materials": [
            {"name": "body", "pbrMetallicRoughness": {"baseColorFactor": [0.35, 0.35, 0.38, 1.0]}},
            {"name": "tyre", "pbrMetallicRoughness": {"baseColorFactor": [0.6, 0.05, 0.03, 1.0]}},
            {"name": "hub", "pbrMetallicRoughness": {"baseColorFactor": [0.03, 0.1, 0.6, 1.0]}}
        ],
        "buffers": [{"byteLength": 0}],
        "bufferViews": [],
        "accessors": [],
    });
    doc["accessors"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "bufferView": 0, "componentType": 5126, "count": count, "type": "VEC3",
            "min": [-0.5, -0.5, -0.5], "max": [0.5, 0.5, 0.5]
        }));
    doc["bufferViews"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({
            "buffer": 0, "byteOffset": 0, "byteLength": bin.len()
        }));
    let normals: Vec<f32> = cube
        .normals
        .iter()
        .flat_map(|n| n.iter().copied())
        .collect();
    let normal = common::glb::accessor(&mut doc, &mut bin, "VEC3", cube.normals.len(), &normals);
    let indices: Vec<u16> = cube.indices.iter().map(|&i| i as u16).collect();
    let index = common::glb::accessor_u16(&mut doc, &mut bin, "SCALAR", indices.len(), &indices);
    for primitive in doc["meshes"].as_array_mut().unwrap().iter_mut() {
        primitive["primitives"][0]["attributes"]["NORMAL"] = serde_json::json!(normal);
        primitive["primitives"][0]["indices"] = serde_json::json!(index);
    }
    doc["buffers"][0]["byteLength"] = serde_json::json!(bin.len());
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// The car's model by the conventions: the body, and each wheel's `wheel_<i>` over its
/// `hub_<i>`, their origins at the wheels' centres as the document has them at rest.
fn modelled_car() -> Vec<u8> {
    let mut nodes = vec![("body", [0.0, BODY[1] / 2.0, 0.0], BODY, 0)];
    for (index, [x, z]) in WHEEL_XZ.iter().enumerate() {
        // A disc of a box, thin along the axle: turned on its steer it shows another face.
        let centre = [*x, -SUSPENSION, *z];
        nodes.push((
            Box::leak(format!("wheel_{index}").into_boxed_str()),
            centre,
            [0.4, 2.0 * RADIUS, 2.0 * RADIUS],
            1,
        ));
        nodes.push((
            Box::leak(format!("hub_{index}").into_boxed_str()),
            centre,
            [0.12; 3],
            2,
        ));
    }
    car_glb(&nodes)
}

/// How many pixels are red (far more red than green): the wheel nodes' material.
fn red(p: &Picture) -> usize {
    p.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| f64::from(px[0]) > 1.6 * f64::from(px[1]) + 25.0)
        .count()
}

#[test]
fn a_vehicle_s_model_draws_its_wheel_nodes_where_the_wheels_are() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let hf = car(false, Some("models/car.glb"))
        .terrain
        .as_ref()
        .unwrap()
        .build()
        .unwrap();
    // A model of a car, as any model.
    let plain = car(false, Some("models/car.glb"));
    r.provide_asset("models/car.glb", modelled_car());
    assert_eq!(r.sync(&plain, Some(&hf)), Vec::<String>::new());
    let as_a_model = picture(&mut r, CAMERA);
    save("render-wheels-model-plain.png", &as_a_model);
    let red_nodes = red(&as_a_model);
    assert!(red_nodes > 200, "the wheel nodes are drawn: {red_nodes}");

    // The same model on a vehicle: at rest its nodes are exactly where the file has them,
    // so the picture is the same, to the pixel.
    let world = car(true, Some("models/car.glb"));
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    let rest = picture(&mut r, CAMERA);
    save("render-wheels-model-rest.png", &rest);
    let worst = rest
        .rgba
        .iter()
        .zip(&as_a_model.rgba)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0);
    // The same geometry through another item: a shadow's edge may differ by a hair.
    let (differing, strong) = rest
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(as_a_model.rgba.as_chunks::<4>().0)
        .fold((0, 0), |(n, m), (a, b)| {
            let worst = (0..4).map(|k| a[k].abs_diff(b[k])).max().unwrap_or(0);
            (n + usize::from(worst > 12), m + usize::from(worst > 40))
        });
    assert!(
        differing <= 120 && strong <= 40,
        "at rest the wheel nodes moved: a pixel differs by {worst}, {differing} differ by more than 12, {strong} by more than 40"
    );
    // (to within an edge pixel: another item, another vertex path)
    assert!(
        (red(&rest) as f64 / red_nodes as f64 - 1.0).abs() < 0.01,
        "the same wheel nodes: {} vs {red_nodes}",
        red(&rest)
    );

    // Steered 90 degrees to the left and rolled half a turn: each front wheel's node is
    // turned where the wheel is (a cube on its side, half turned: the same cube over the
    // hub), the body's row shows nothing of them twice, and the rear ones did not move.
    let front = WheelPose {
        suspension_m: SUSPENSION,
        steer_deg: 90.0,
        spin_deg: 180.0,
    };
    let rear = WheelPose {
        suspension_m: SUSPENSION,
        steer_deg: 0.0,
        spin_deg: 0.0,
    };
    r.set_wheels(BTreeMap::from([(
        EntityId(1),
        vec![front, front, rear, rear],
    )]));
    let turned = picture(&mut r, CAMERA);
    save("render-wheels-model.png", &turned);
    let fl = pixel_of(&rest, &CAMERA, wheel_centre(0, None));
    let rl = pixel_of(&rest, &CAMERA, wheel_centre(2, None));
    assert!(
        changed_near(&rest, &turned, fl, 45) > 100,
        "the front wheel node turned"
    );
    assert!(
        changed_near(&rest, &turned, rl, 30) <= 60,
        "the rear wheel node stayed"
    );
    let red_turned = red(&turned);
    assert!(
        (red_turned as f64 / red_nodes as f64 - 1.0).abs() < 0.15,
        "the wheel nodes are drawn once: {red_turned} vs {red_nodes}"
    );
}
