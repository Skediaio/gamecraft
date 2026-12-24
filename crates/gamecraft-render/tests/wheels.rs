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
use glam::DVec3;
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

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

/// Whether a pixel within `r` of `at` is the metal of a hub or a spoke.
fn metal_near(p: &Picture, at: (i64, i64), r: i64) -> bool {
    (-r..=r).any(|dy| (-r..=r).any(|dx| is_metal(pixel(p, (at.0 + dx, at.1 + dy)))))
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
    let nodes: Vec<serde_json::Value> = nodes
        .iter()
        .map(|(name, c, s, material)| {
            serde_json::json!({ "name": name, "mesh": material, "translation": c, "scale": s })
        })
        .collect();
    let roots: Vec<usize> = (0..nodes.len()).collect();
    glb_of(
        &nodes,
        &roots,
        &[
            ([0.35, 0.35, 0.38], [1.0; 3]),
            ([0.6, 0.05, 0.03], [1.0; 3]),
            ([0.03, 0.1, 0.6], [1.0; 3]),
        ],
    )
}

/// A GLB of `nodes`, the `roots` in its scene, over boxes centred on their origins: the mesh
/// `i` is the box of the `i`th colour and size of `boxes`.
fn glb_of(nodes: &[serde_json::Value], roots: &[usize], boxes: &[([f64; 3], [f64; 3])]) -> Vec<u8> {
    let cube = mesh::unit_box();
    let mut bin: Vec<u8> = Vec::new();
    let mut doc = serde_json::json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": roots}],
        "nodes": nodes,
        "meshes": (0..boxes.len()).map(|m| serde_json::json!({
            "primitives": [{"attributes": {}, "material": m}]
        })).collect::<Vec<_>>(),
        "materials": boxes.iter().enumerate().map(|(i, ([r, g, b], _))| serde_json::json!({
            "name": format!("colour {i}"),
            "pbrMetallicRoughness": {"baseColorFactor": [*r, *g, *b, 1.0]}
        })).collect::<Vec<_>>(),
        "buffers": [{"byteLength": 0}],
        "bufferViews": [],
        "accessors": [],
    });
    for (i, (_, size)) in boxes.iter().enumerate() {
        let size = size.map(|v| v as f32);
        // The unit box stands on the origin: moved down half a metre, its centre is the origin.
        let positions: Vec<f32> = cube
            .positions
            .iter()
            .flat_map(|p| [p[0] * size[0], (p[1] - 0.5) * size[1], p[2] * size[2]])
            .collect();
        let at =
            common::glb::accessor(&mut doc, &mut bin, "VEC3", cube.positions.len(), &positions);
        doc["meshes"][i]["primitives"][0]["attributes"]["POSITION"] = serde_json::json!(at);
    }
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

// ------------------------------------------------------------------ what hangs under a wheel (120)

const RIMMED: &str = "models/car-rimmed.glb";
/// Where the middle of a rim's block is from its wheel's centre, for a wheel on the car's
/// left (+x): on the wheel's outer face and off its middle, so that a turn of the wheel shows.
const RIM: [f64; 3] = [0.17, 0.2, 0.0];
/// Where the middle of a hub's arm is from the wheel's centre: over the tyre, behind the axle.
const ARM: [f64; 3] = [0.0, 0.42, 0.15];

/// The car's model laid out as the M1114's is (request 120): `wheel_<i>` is a node without a
/// mesh over the tyre's levels `wheel_<i>_LOD0..2` (grey) and over the node `rim_<i>`, without
/// a mesh too, over its own levels `rim_<i>_LOD0..2`: blue, red and green, so a picture says
/// which level it shows; their sizes are in the meshes, as an exporter that applies them leaves
/// them. `hub_<i>` carries a yellow `arm_<i>`. The tyres' levels come before
/// their wheel's node in the file for the even wheels and after it for the odd ones.
fn rimmed_car() -> Vec<u8> {
    const GREY: usize = 0;
    const RIM_LEVELS: [usize; 3] = [1, 2, 3];
    const YELLOW: usize = 4;
    const TYRE: usize = 5;
    let mut nodes = vec![serde_json::json!({
        "name": "body", "mesh": GREY, "translation": [0.0, BODY[1] / 2.0, 0.0], "scale": BODY
    })];
    let mut roots = vec![0];
    for (index, [x, z]) in WHEEL_XZ.iter().enumerate() {
        let centre = [*x, -SUSPENSION, *z];
        let at = nodes.len();
        let (wheel, tyres) = if index % 2 == 0 {
            (at + 3, [at, at + 1, at + 2])
        } else {
            (at, [at + 1, at + 2, at + 3])
        };
        let (rim, rims) = (at + 4, [at + 5, at + 6, at + 7]);
        let (hub, arm) = (at + 8, at + 9);
        let mut made = vec![serde_json::Value::Null; 10];
        made[wheel - at] = serde_json::json!({
            "name": format!("wheel_{index}"), "translation": centre,
            "children": [tyres[0], tyres[1], tyres[2], rim]
        });
        made[rim - at] = serde_json::json!({
            "name": format!("rim_{index}"), "translation": [RIM[0] * x.signum(), RIM[1], RIM[2]],
            "children": rims
        });
        for level in 0..3 {
            made[tyres[level] - at] = serde_json::json!({
                "name": format!("wheel_{index}_LOD{level}"), "mesh": TYRE
            });
            made[rims[level] - at] = serde_json::json!({
                "name": format!("rim_{index}_LOD{level}"), "mesh": RIM_LEVELS[level]
            });
        }
        made[hub - at] = serde_json::json!({
            "name": format!("hub_{index}"), "translation": centre, "children": [arm]
        });
        made[arm - at] = serde_json::json!({
            "name": format!("arm_{index}"), "mesh": YELLOW, "translation": ARM
        });
        nodes.extend(made);
        roots.extend([wheel, hub]);
    }
    glb_of(
        &nodes,
        &roots,
        &[
            ([0.35, 0.35, 0.38], [1.0; 3]),
            ([0.03, 0.1, 0.6], [0.1, 0.2, 0.2]),
            ([0.6, 0.05, 0.03], [0.1, 0.2, 0.2]),
            ([0.04, 0.5, 0.04], [0.1, 0.2, 0.2]),
            ([0.6, 0.5, 0.02], [0.1; 3]),
            ([0.35, 0.35, 0.38], [0.3, 2.0 * RADIUS, 2.0 * RADIUS]),
        ],
    )
}

fn is_blue(px: [u8; 4]) -> bool {
    let [r, g, b, _] = px.map(f64::from);
    b > 1.5 * g + 10.0 && b > 1.8 * r + 10.0
}

fn is_red(px: [u8; 4]) -> bool {
    let [r, g, b, _] = px.map(f64::from);
    r > 1.8 * g + 20.0 && r > 1.8 * b + 20.0
}

/// The green of a rim's coarsest level: greener than the grass, which is half as red.
fn is_green(px: [u8; 4]) -> bool {
    let [r, g, b, _] = px.map(f64::from);
    g > 2.0 * r + 15.0 && g > 1.8 * b + 15.0
}

fn is_yellow(px: [u8; 4]) -> bool {
    let [r, g, b, _] = px.map(f64::from);
    r > 2.2 * b + 15.0 && g > 1.8 * b + 15.0
}

fn near(p: &Picture, at: (i64, i64), r: i64, is: fn([u8; 4]) -> bool) -> bool {
    (-r..=r).any(|dy| (-r..=r).any(|dx| is(pixel(p, (at.0 + dx, at.1 + dy)))))
}

/// How many pixels within `half` of `at` have the colour.
fn count_near(p: &Picture, at: (i64, i64), half: i64, is: fn([u8; 4]) -> bool) -> usize {
    (-half..=half)
        .flat_map(|dy| (-half..=half).map(move |dx| (dx, dy)))
        .filter(|(dx, dy)| is(pixel(p, (at.0 + dx, at.1 + dy))))
        .count()
}

/// A point of wheel `index`'s own frame in the world, the wheel steered and spun as `pose`
/// says: spun about its axle (forward rolling brings its top forward, to -z), then steered
/// about the vertical (positive to the left), at the end of its spring.
fn on_wheel(index: usize, pose: WheelPose, p: [f64; 3]) -> [f64; 3] {
    let turn = glam::DQuat::from_rotation_y(gamecraft_math::deg_to_rad(pose.steer_deg))
        * glam::DQuat::from_rotation_x(-gamecraft_math::deg_to_rad(pose.spin_deg));
    let centre = DVec3::from_array(wheel_centre(index, Some(pose)));
    (centre + turn * DVec3::from_array(p)).to_array()
}

/// From the car's left, on the front left wheel.
const WHEEL_SIDE: Camera = Camera {
    position: [4.2, 0.9, -1.9],
    target: [1.25, 0.4, -1.3],
    fov_y_deg: 40.0,
};

/// Request 120: a wheel's node is drawn with everything that hangs under it. The rim, a node
/// without a mesh whose levels are nodes of their own, is on its wheel at rest, goes round
/// with it as it rolls and turns with it as it steers; the arm under the hub steers and does
/// not spin; whichever of a wheel's nodes comes first in the file. Nothing is drawn twice and
/// nothing is drawn out of sight.
#[test]
fn what_hangs_under_a_wheel_s_node_turns_and_steers_with_the_wheel() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let world = car(true, Some(RIMMED));
    let hf = world.terrain.as_ref().unwrap().build().unwrap();
    let (empty, _) = flat();
    assert_eq!(r.sync(&empty, Some(&hf)), Vec::<String>::new());
    let bare = picture(&mut r, WHEEL_SIDE);
    r.provide_asset(RIMMED, rimmed_car());
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    let straight = WheelPose {
        suspension_m: SUSPENSION,
        steer_deg: 0.0,
        spin_deg: 0.0,
    };
    let mut found = Vec::new();
    for (name, pose) in [
        ("rest", straight),
        (
            "rolled",
            WheelPose {
                spin_deg: 90.0,
                ..straight
            },
        ),
        (
            "steered",
            WheelPose {
                steer_deg: 30.0,
                spin_deg: 90.0,
                suspension_m: SUSPENSION - 0.05,
            },
        ),
    ] {
        r.set_wheels(poses(pose, pose));
        let p = picture(&mut r, WHEEL_SIDE);
        save(&format!("render-wheels-rim-{name}.png"), &p);
        println!(
            "{name}: {} draws, {} instances in the view, {} triangles (without the car {}, {}, {})",
            p.stats.draws,
            p.stats.instances,
            p.stats.triangles,
            bare.stats.draws,
            bare.stats.instances,
            bare.stats.triangles
        );
        let rim = pixel_of(&p, &WHEEL_SIDE, on_wheel(0, pose, RIM));
        // The arm is the hub's: steered, never spun.
        let unspun = WheelPose {
            spin_deg: 0.0,
            ..pose
        };
        let arm = pixel_of(&p, &WHEEL_SIDE, on_wheel(0, unspun, ARM));
        let blue = count_near(&p, rim, 60, is_blue);
        println!(
            "{name}: the rim at {rim:?} {:?}, {blue} blue pixels about it; the arm at {arm:?} {:?}",
            pixel(&p, rim),
            pixel(&p, arm)
        );
        found.push((
            name,
            near(&p, rim, 1, is_blue),
            near(&p, arm, 1, is_yellow),
            // The block is about 26 pixels wide: once, not twice.
            (200..1800).contains(&blue),
        ));
    }
    // The wheel in front on the right, whose node comes before its levels in the file: seen
    // from its own side.
    r.set_wheels(poses(straight, straight));
    let other_side = Camera {
        position: [-4.2, 0.9, -1.9],
        target: [-1.25, 0.4, -1.3],
        fov_y_deg: 40.0,
    };
    let p = picture(&mut r, other_side);
    let rim = pixel_of(
        &p,
        &other_side,
        on_wheel(1, straight, [-RIM[0], RIM[1], RIM[2]]),
    );
    let right = near(&p, rim, 1, is_blue);
    // The whole car in one view: the body, and of each wheel its tyre, its rim and its hub's
    // arm, thirteen instances and no more.
    let all = Camera {
        position: [9.0, 3.0, -2.0],
        target: [0.0, 0.5, 0.0],
        fov_y_deg: 50.0,
    };
    let whole = picture(&mut r, all);
    save("render-wheels-rim-whole.png", &whole);
    assert_eq!(r.sync(&empty, Some(&hf)), Vec::<String>::new());
    let none = picture(&mut r, all);
    println!(
        "the whole car: {} draws, {} instances (without it {}, {})",
        whole.stats.draws, whole.stats.instances, none.stats.draws, none.stats.instances
    );
    assert_eq!(whole.stats.instances - none.stats.instances, 13);
    assert_eq!(
        found,
        vec![
            ("rest", true, true, true),
            ("rolled", true, true, true),
            ("steered", true, true, true)
        ],
        "the rim, the arm, the rim once"
    );
    assert!(right, "the rim of the right wheel: {:?}", pixel(&p, rim));
}

/// The levels of a vehicle: what hangs under a wheel is drawn at the level the rest of the
/// vehicle is, by the distances its `model` component says, and `stats.models` says which.
#[test]
fn a_wheel_s_parts_change_level_with_the_vehicle_and_the_figures_say_which() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let mut world = car(true, Some(RIMMED));
    let hf = world.terrain.as_ref().unwrap().build().unwrap();
    for c in &mut world.entity_mut(EntityId(1)).unwrap().components {
        if let Component::Model(m) = c {
            m.lod_distances_m = Some(vec![5.0, 9.0]);
            m.draw_distance_m = Some(60.0);
        }
    }
    world.validate().unwrap();
    r.provide_asset(RIMMED, rimmed_car());
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    let rest = WheelPose {
        suspension_m: SUSPENSION,
        steer_deg: 0.0,
        spin_deg: 0.0,
    };
    let colours: [fn([u8; 4]) -> bool; 3] = [is_blue, is_red, is_green];
    let mut found = Vec::new();
    // The field of the rule's reference view: its distances are metres.
    for (level, metres) in [(0, 5.0), (1, 8.0), (2, 13.0)] {
        let camera = Camera {
            // From the car's right, where the sun is on the wheels.
            position: [-1.25 - metres, 0.6, -1.3],
            target: [-1.25, 0.4, -1.3],
            fov_y_deg: 60.0,
        };
        let p = picture(&mut r, camera);
        save(&format!("render-wheels-rim-level-{level}.png"), &p);
        let rim = pixel_of(&p, &camera, on_wheel(1, rest, [-RIM[0], RIM[1], RIM[2]]));
        let shows: Vec<bool> = colours.iter().map(|is| near(&p, rim, 1, *is)).collect();
        let row = p.stats.models.first().expect("the car's row").clone();
        let drawn: Vec<(usize, usize)> =
            row.levels.iter().map(|l| (l.level, l.instances)).collect();
        println!(
            "{metres} m: rim {:?}, levels {drawn:?}, ends {:?}",
            pixel(&p, rim),
            row.until_m
        );
        found.push((shows, drawn));
    }
    let only = |level: usize| {
        (
            (0..3).map(|k| k == level).collect::<Vec<_>>(),
            (0..3)
                .map(|k| (k, usize::from(k == level)))
                .collect::<Vec<_>>(),
        )
    };
    assert_eq!(found, vec![only(0), only(1), only(2)]);
}

/// Request 120's question about the figures: a vehicle at 10, 40 and 120 m is drawn at its
/// levels 0, 1 and 2 and `stats.models` says so, in a view of the rule's own field; through a
/// narrow field the same vehicle keeps its finest level, as far as the field magnifies, and
/// the figures say by how much (`detail_scale`).
#[test]
fn a_vehicle_far_away_is_at_a_coarser_level_unless_the_field_magnifies() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let world = car(true, Some(RIMMED));
    let hf = world.terrain.as_ref().unwrap().build().unwrap();
    r.provide_asset(RIMMED, rimmed_car());
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    let mut found = Vec::new();
    for (metres, fov_y_deg) in [
        (10.0, 60.0),
        (40.0, 60.0),
        (120.0, 60.0),
        (40.0, 14.0),
        (120.0, 5.0),
    ] {
        let camera = Camera {
            position: [metres, 1.5, 0.0],
            target: [0.0, 0.8, 0.0],
            fov_y_deg,
        };
        let p = picture(&mut r, camera);
        let row = p.stats.models.first().expect("the car's row").clone();
        let level = row.levels.iter().find(|l| l.instances > 0).map(|l| l.level);
        println!(
            "{metres} m, {fov_y_deg} degrees: level {level:?}, ends {:?}, scale {}",
            row.until_m, p.stats.detail_scale
        );
        found.push((level, (p.stats.detail_scale * 100.0).round() as i64));
    }
    assert_eq!(
        found,
        vec![
            (Some(0), 100),
            (Some(1), 100),
            (Some(2), 100),
            // tan 30 over tan 7, and over tan 2.5.
            (Some(0), 470),
            (Some(0), 1322),
        ]
    );
}

// ------------------------------------------------------------------ the wheel model's wheels

/// The oracle car of the suspension scene of `gamecraft-wasmcheck` (`vehicle-suspension-drop`):
/// a red box 1.8 x 0.6 x 4 m of 1200 kg on four tyres of 220 kPa and 35 kg, its front wheels
/// steering and its rear wheels driven, a metre above flat ground. Without `vehicle` it is
/// the box that falls and rests: the same picture, without wheels.
fn tyred_car(vehicle: bool) -> (World, gamecraft_world::HeightField) {
    let mut world = World::new("drop", 1);
    let terrain = Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 15.0;
    world.environment.cloud_cover = 0.2;
    let mut components: Vec<Component> = vec![
        serde_json::from_value(serde_json::json!({
            "type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0], "color": [0.75, 0.12, 0.1]
        }))
        .unwrap(),
    ];
    if vehicle {
        components.push(
            serde_json::from_value(serde_json::json!({"type": "body", "mass_kg": 1200.0})).unwrap(),
        );
        let wheel = |x: f64, z: f64| {
            serde_json::json!({
                "position": [x, 0.0, z], "steer": z < 0.0, "drive": z > 0.0,
                "tyre_pressure_kpa": 220.0, "wheel_mass_kg": 35.0
            })
        };
        components.push(
            serde_json::from_value(serde_json::json!({
                "type": "vehicle",
                "wheels": [wheel(-0.8, -1.3), wheel(0.8, -1.3), wheel(-0.8, 1.3), wheel(0.8, 1.3)],
                "engine_force_n": 4000.0, "drag": 40.0
            }))
            .unwrap(),
        );
    }
    world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [0.0, 1.65, 0.0],
            components,
            ..EntityDraft::default()
        })
        .unwrap();
    world.validate().unwrap();
    (world, hf)
}

/// The world of the car with its entity where the simulation has its body, as a host writes
/// it before every frame.
fn placed(mut world: World, sim: &gamecraft_sim::Sim) -> World {
    let rigid = sim.rigid_body(EntityId(1)).expect("the car is a body");
    let e = world.entity_mut(EntityId(1)).unwrap();
    e.position = rigid.position;
    e.rotation_y_deg = rigid.orientation.yaw_deg;
    e.pitch_deg = rigid.orientation.pitch_deg;
    e.roll_deg = rigid.orientation.roll_deg;
    world
}

/// What the simulation says of the car's wheels, as the hosts hand it to the renderer.
fn poses_of(sim: &gamecraft_sim::Sim) -> Vec<WheelPose> {
    sim.vehicle(EntityId(1))
        .unwrap()
        .wheels
        .iter()
        .map(WheelPose::of)
        .collect()
}

/// The world centre of wheel `index` as the document hangs it and the pose says it is.
fn centre_of(world: &World, index: usize, pose: &WheelPose) -> [f64; 3] {
    let e = world.entity(EntityId(1)).unwrap();
    let wheel = e.vehicle().unwrap().wheels[index];
    let own = DVec3::from_array(wheel.position) - DVec3::Y * pose.suspension_m;
    (e.orientation().quaternion() * own + DVec3::from_array(e.position)).to_array()
}

/// From the car's left, far enough that both left wheels are seen whole.
const SIDE: Camera = Camera {
    position: [7.0, 0.9, 0.0],
    target: [0.0, 0.45, 0.0],
    fov_y_deg: 45.0,
};

#[test]
fn a_car_on_tyres_is_drawn_where_the_wheel_model_has_its_wheels() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (world, hf) = tyred_car(true);
    let (bare, _) = tyred_car(false);
    let mut sim = gamecraft_sim::Sim::new(world.clone()).unwrap();
    let drawn = |r: &mut WorldRenderer, world: &World, poses: Vec<WheelPose>| -> Picture {
        assert_eq!(r.sync(world, Some(&hf)), Vec::<String>::new());
        r.set_wheels(BTreeMap::from([(EntityId(1), poses)]));
        picture(r, SIDE)
    };
    let wheels = || {
        world
            .entity(EntityId(1))
            .unwrap()
            .vehicle()
            .unwrap()
            .wheels
            .clone()
    };
    let rest_poses = || wheels().iter().map(WheelPose::at_rest).collect::<Vec<_>>();

    // Mid-landing: the car fell a metre and its springs are deep in their travel.
    sim.step(33);
    let landing = poses_of(&sim);
    assert!(
        landing[1].suspension_m < SUSPENSION - 0.1 && landing[3].suspension_m < SUSPENSION - 0.1,
        "the springs are compressed mid-landing: {:?}",
        landing
    );
    let mid = placed(world.clone(), &sim);
    let mid_landing = drawn(&mut r, &mid, landing.clone());
    save("render-wheels-tyres-landing.png", &mid_landing);
    // In the body's shadow, low over the ground, the wheels are dark: a spoke's metal
    // somewhere round the centre, and the picture unlike the same body without wheels.
    let no_wheels = drawn(&mut r, &placed(bare.clone(), &sim), Vec::new());
    let as_document = drawn(&mut r, &mid, rest_poses());
    for index in [1, 3] {
        let at = pixel_of(&mid_landing, &SIDE, centre_of(&mid, index, &landing[index]));
        assert!(
            metal_near(&mid_landing, at, 5),
            "the hub of wheel {index} where the wheel model has it: {:?}",
            pixel(&mid_landing, at)
        );
        assert!(
            changed_near(&mid_landing, &no_wheels, at, 20) > 200,
            "wheel {index} is drawn mid-landing: {}",
            changed_near(&mid_landing, &no_wheels, at, 20)
        );
        assert!(
            changed_near(&mid_landing, &as_document, at, 30) > 100,
            "wheel {index} is not at its rest length mid-landing"
        );
    }

    // At rest, five seconds on: the springs carry the body, the tyres their squash.
    sim.step(300);
    let settled = poses_of(&sim);
    for pose in &settled {
        assert!(
            (0.06..0.10).contains(&(SUSPENSION - pose.suspension_m)),
            "the static sag of the strut: {settled:?}"
        );
        assert_eq!(pose.steer_deg, 0.0);
        assert!(
            pose.spin_deg < 1.0 || pose.spin_deg > 359.0,
            "nothing rolled: {settled:?}"
        );
    }
    let still = placed(world.clone(), &sim);
    let rest = drawn(&mut r, &still, settled.clone());
    save("render-wheels-tyres-rest.png", &rest);
    let no_wheels = drawn(&mut r, &placed(bare, &sim), Vec::new());
    let as_document = drawn(&mut r, &still, rest_poses());
    for index in [1, 3] {
        let centre = centre_of(&still, index, &settled[index]);
        let at = pixel_of(&rest, &SIDE, centre);
        assert!(
            metal_near(&rest, at, 4),
            "the hub of wheel {index}: {:?}",
            pixel(&rest, at)
        );
        for (dx, dy, dz) in [(0.0, 0.85, 0.0), (0.0, 0.0, 0.85), (0.0, 0.0, -0.85)] {
            let on_ring = [
                centre[0] + dx * RADIUS,
                centre[1] + dy * RADIUS,
                centre[2] + dz * RADIUS,
            ];
            let ring = pixel_of(&rest, &SIDE, on_ring);
            assert!(
                is_dark(pixel(&rest, ring)),
                "the tyre at {on_ring:?}: {:?}",
                pixel(&rest, ring)
            );
        }
        // Drawn, where the wheel is, and not where the document hangs it.
        assert!(
            changed_near(&rest, &no_wheels, at, 30) > 300,
            "wheel {index} is drawn: {}",
            changed_near(&rest, &no_wheels, at, 30)
        );
        assert!(
            changed_near(&rest, &as_document, at, 30) > 100,
            "wheel {index} sits on its sag, not at its rest length"
        );
    }

    // Driven: the steering wheels turn with the input and every wheel rolls.
    sim.set_vehicle_input(
        EntityId(1),
        gamecraft_sim::VehicleInput {
            throttle: 0.4,
            steer: 0.5,
            ..gamecraft_sim::VehicleInput::ZERO
        },
    )
    .unwrap();
    sim.step(60);
    let driven = poses_of(&sim);
    assert!((driven[0].steer_deg - 22.5).abs() < 1.0, "{driven:?}");
    assert!((driven[1].steer_deg - 22.5).abs() < 1.0, "{driven:?}");
    assert_eq!(driven[2].steer_deg, 0.0);
    assert_eq!(driven[3].steer_deg, 0.0);
    assert!(
        driven
            .iter()
            .all(|p| p.spin_deg > 0.0 && p.spin_deg < 360.0),
        "{driven:?}"
    );
    let going = placed(world.clone(), &sim);
    let drive = drawn(&mut r, &going, driven.clone());
    save("render-wheels-tyres-driven.png", &drive);
    // The same body with the wheels straight: round the front left wheel the steering shows.
    let straight = |pose: &WheelPose| WheelPose {
        steer_deg: 0.0,
        ..*pose
    };
    let unsteered = drawn(&mut r, &going, driven.iter().map(straight).collect());
    let fl = pixel_of(&drive, &SIDE, centre_of(&going, 1, &driven[1]));
    assert!(
        changed_near(&drive, &unsteered, fl, 40) > 100,
        "the front wheel steers: {}",
        changed_near(&drive, &unsteered, fl, 40)
    );
    // And with every wheel turned back half a spoke's share: round the rear left wheel, which
    // only rolls, the spokes are between those of the picture.
    let unrolled = |pose: &WheelPose| WheelPose {
        spin_deg: pose.spin_deg - 36.0,
        ..*pose
    };
    let halted = drawn(&mut r, &going, driven.iter().map(unrolled).collect());
    let rl = pixel_of(&drive, &SIDE, centre_of(&going, 3, &driven[3]));
    assert!(
        changed_near(&drive, &halted, rl, 30) > 150,
        "the rear wheel rolls: {}",
        changed_near(&drive, &halted, rl, 30)
    );
}
