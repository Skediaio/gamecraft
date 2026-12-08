//! A ring mount drawn on a real GPU (`docs/design/physics.md`, *A ring mount*): a vehicle
//! whose model has the nodes its gunner's seat names in `mount` draws the ring and the cradle
//! as the file has them at rest, and turned as the simulation says through
//! [`WorldRenderer::set_mounts`], between syncs (nothing is rebuilt): the muzzle the picture
//! draws is where the simulation's round leaves ([`gamecraft_world::RingMount::muzzle_at`]).
//! The pictures are written to `out/render-mount*.png`. The GPU tests skip without an adapter
//! (and fail with `GAMECRAFT_REQUIRE_GPU=1`). The frames are tested without a GPU in
//! `src/mounts.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    dead_code
)]

use gamecraft_render::{
    Camera, MountPose, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu, mesh,
};
mod common;

use gamecraft_world::{
    Component, EntityDraft, EntityId, Model, RingMount, Terrain, TerrainSource, World,
};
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

const BODY: [f64; 3] = [2.0, 0.8, 4.0];
const WHEEL_XZ: [[f64; 2]; 4] = [[1.25, -1.3], [-1.25, -1.3], [1.25, 1.3], [-1.25, 1.3]];
const RADIUS: f64 = 0.35;
const SUSPENSION: f64 = 0.3;
const CAR_AT: [f64; 3] = [0.0, RADIUS + SUSPENSION, 0.0];
const ASSET: &str = "models/car-mount.glb";

/// The mount of the gunner's seat: the ring's axis over the roof, the cradle's at 1.1 m,
/// the muzzle a metre ahead of the trunnion and 10 cm above it.
const TRUNNION: [f64; 3] = [0.0, 1.1, 0.2];
const MUZZLE: [f64; 3] = [0.0, 1.1, -0.7];

fn car() -> World {
    let mut world = World::new("yard", 1);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world.environment.time_of_day_h = 14.0;
    world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: CAR_AT,
            components: vec![
                Component::Model(Model::of(ASSET)),
                serde_json::from_value(serde_json::json!({"type": "body"})).unwrap(),
                serde_json::from_value(serde_json::json!({
                    "type": "vehicle",
                    "wheels": WHEEL_XZ.iter().map(|[x, z]| serde_json::json!({
                        "position": [*x, 0.0, *z], "radius_m": RADIUS, "suspension_m": SUSPENSION
                    })).collect::<Vec<_>>(),
                    "seats": [
                        {"id": "driver", "role": "driver", "position": [-0.4, 0.1, -0.5],
                         "exit": [-1.6, 0.0, -0.5]},
                        {"id": "gunner", "role": "gunner", "position": [0.4, 0.1, 0.2],
                         "exit": [1.6, 0.0, 0.2],
                         "mount": {
                             "ring": "ring", "cradle": "cradle",
                             "trunnion": TRUNNION, "muzzle": MUZZLE,
                             "launcher": {"muzzle_velocity_mps": 800, "dispersion_mrad": 0}
                         }}
                    ]
                }))
                .unwrap(),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    world.validate().unwrap();
    world
}

fn mount_of(world: &World) -> RingMount {
    world.entity(EntityId(1)).unwrap().vehicle().unwrap().seats[1]
        .mount
        .clone()
        .unwrap()
}

/// A point of the entity's own frame, in the world.
fn to_world(p: [f64; 3]) -> [f64; 3] {
    [CAR_AT[0] + p[0], CAR_AT[1] + p[1], CAR_AT[2] + p[2]]
}

/// A GLB of centred cubes with three materials: a grey body, red (the cradle's barrel),
/// blue (the ring). The body; each wheel's `wheel_<i>` over its `hub_<i>` as the conventions
/// have them; and the mount's nodes: `ring`, its origin at the trunnion, with a plate under
/// the cradle and the `cradle` under it, whose origin is the trunnion too and which carries
/// a barrel through the trunnion to the muzzle and a breech box behind it (a node with
/// triangles under the cradle, moved with it).
fn mount_glb() -> Vec<u8> {
    let cube = mesh::unit_box();
    let mut bin: Vec<u8> = Vec::new();
    // The unit box stands on the origin: moved down half a metre, its centre is the origin.
    for p in cube.positions {
        for v in [p[0], p[1] - 0.5, p[2]] {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let count = (bin.len() / 12) as u64;
    let block = |mesh: usize, c: [f64; 3], s: [f64; 3]| serde_json::json!({ "mesh": mesh, "translation": c, "scale": s });
    let mut nodes = vec![
        block(0, [0.0, BODY[1] / 2.0, 0.0], BODY),
        // 1: the ring, at the trunnion; 2: its plate, just under the barrel, round the axis.
        serde_json::json!({ "translation": TRUNNION, "children": [2, 3] }),
        block(2, [0.0, -0.14, 0.0], [0.7, 0.14, 0.7]),
        // 3: the cradle, its origin the trunnion; 4: the barrel, 1.8 m through it, its
        // muzzle 0.9 m ahead; 5: a breech box behind it.
        serde_json::json!({ "translation": [0.0, 0.0, 0.0], "children": [4, 5] }),
        block(1, [0.0, 0.0, 0.0], [0.16, 0.16, 1.8]),
        block(0, [0.0, 0.02, 0.75], [0.3, 0.32, 0.5]),
    ];
    let mut roots = vec![0, 1];
    for (index, [x, z]) in WHEEL_XZ.iter().enumerate() {
        let centre = [*x, -SUSPENSION, *z];
        let wheel = nodes.len();
        nodes.push(serde_json::json!({
            "name": format!("wheel_{index}"), "translation": centre,
            "scale": [0.4, 2.0 * RADIUS, 2.0 * RADIUS], "mesh": 1, "children": [wheel + 1]
        }));
        nodes.push(serde_json::json!({
            "name": format!("hub_{index}"), "translation": centre, "scale": [0.12, 0.12, 0.12], "mesh": 2
        }));
        roots.push(wheel);
    }
    // The names of the mount's nodes, as the document names them.
    nodes[1]["name"] = serde_json::json!("ring");
    nodes[2]["name"] = serde_json::json!("ring_block");
    nodes[3]["name"] = serde_json::json!("cradle");
    nodes[4]["name"] = serde_json::json!("cradle_barrel");
    nodes[5]["name"] = serde_json::json!("cradle_breech");
    nodes[0]["name"] = serde_json::json!("body");
    let mut doc = serde_json::json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": roots}],
        "nodes": nodes,
        "meshes": (0..3).map(|m| serde_json::json!({
            "primitives": [{"attributes": {"POSITION": 0}, "material": m}]
        })).collect::<Vec<_>>(),
        "materials": [
            {"name": "body", "pbrMetallicRoughness": {"baseColorFactor": [0.35, 0.35, 0.38, 1.0]}},
            {"name": "cradle", "pbrMetallicRoughness": {"baseColorFactor": [0.6, 0.05, 0.03, 1.0]}},
            {"name": "ring", "pbrMetallicRoughness": {"baseColorFactor": [0.03, 0.1, 0.6, 1.0]}}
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

/// Off the car's front, to its left and above the roof: the barrel seen end-on as it points
/// the car's way and broadside once the ring turned it to the left.
const CAMERA: Camera = Camera {
    position: [-3.2, 3.2, -6.0],
    target: [0.0, 1.0, 0.2],
    fov_y_deg: 50.0,
};

fn picture(r: &mut WorldRenderer) -> Picture {
    r.render(&PictureRequest {
        width: 640,
        height: 400,
        camera: CAMERA,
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

/// Where `point` is in the picture, in pixels.
fn pixel_of(p: &Picture, point: [f64; 3]) -> (i64, i64) {
    let aspect = f64::from(p.width) / f64::from(p.height);
    let [x, y] = CAMERA.project(point, aspect).expect("the point is in view");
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

/// The red of the barrel's material (far more red than green): neither the sky nor the
/// ground nor the body is.
fn is_red(px: [u8; 4]) -> bool {
    f64::from(px[0]) > 1.6 * f64::from(px[1]) + 25.0
}

/// The blue of the ring's material, in shade or in light: far more blue than green and than
/// red, which neither the sky (nearly as green as blue) nor the ground nor the body is.
fn is_blue(px: [u8; 4]) -> bool {
    let [r, g, b, _] = px.map(f64::from);
    b > 1.5 * g + 10.0 && b > 1.8 * r + 10.0
}

/// Whether a pixel within `r` of `at` has the colour.
fn near(p: &Picture, at: (i64, i64), r: i64, is: fn([u8; 4]) -> bool) -> bool {
    (-r..=r).any(|dy| (-r..=r).any(|dx| is(pixel(p, (at.0 + dx, at.1 + dy)))))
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

fn poses(pose: MountPose) -> BTreeMap<EntityId, Vec<MountPose>> {
    BTreeMap::from([(EntityId(1), vec![pose])])
}

/// A little behind the muzzle, along the bore: a point surely inside the barrel.
fn behind_the_muzzle(mount: &RingMount, bearing_deg: f64, elevation_deg: f64) -> [f64; 3] {
    let tip = mount.muzzle_at(bearing_deg, elevation_deg);
    let trunnion = mount.trunnion;
    let along = {
        let d = [
            tip[0] - trunnion[0],
            tip[1] - trunnion[1],
            tip[2] - trunnion[2],
        ];
        let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        d.map(|c| c / length)
    };
    [
        tip[0] - 0.15 * along[0],
        tip[1] - 0.15 * along[1],
        tip[2] - 0.15 * along[2],
    ]
}

#[test]
fn a_seat_s_ring_mount_is_drawn_as_the_file_has_it_and_turned_as_the_simulation_says() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let world = car();
    let hf = world.terrain.as_ref().unwrap().build().unwrap();
    r.provide_asset(ASSET, mount_glb());
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    let mount = mount_of(&world);

    // At rest: the ring's block over the roof, the barrel pointing the car's way, its muzzle
    // where the document has it.
    let rest = picture(&mut r);
    save("render-mount.png", &rest);
    // A point of the ring's plate, beside the barrel and clear of it from the camera.
    let ring_at = pixel_of(&rest, to_world([-0.22, 1.03, 0.2]));
    assert!(
        near(&rest, ring_at, 2, is_blue),
        "the ring over the roof: {:?}",
        pixel(&rest, ring_at)
    );
    let muzzle = pixel_of(&rest, to_world(MUZZLE));
    assert!(
        near(&rest, muzzle, 2, is_red),
        "the barrel's muzzle: {:?}",
        pixel(&rest, muzzle)
    );

    // Turned 90 degrees to the left: nothing is rebuilt, the ring stays over its axis and
    // the barrel points west, its muzzle where the simulation's round leaves.
    let turned_pose = MountPose {
        bearing_deg: 90.0,
        elevation_deg: 0.0,
    };
    let builds = r.rebuild_count();
    r.set_mounts(poses(turned_pose));
    let turned = picture(&mut r);
    save("render-mount-turned.png", &turned);
    assert_eq!(
        r.rebuild_count(),
        builds,
        "a pose of a mount is not a rebuild"
    );
    assert_eq!(r.mount_poses(), &poses(turned_pose));
    let now = behind_the_muzzle(&mount, 90.0, 0.0);
    let now_at = pixel_of(&turned, to_world(now));
    assert!(
        near(&turned, now_at, 3, is_red),
        "the barrel turned west: {:?}",
        pixel(&turned, now_at)
    );
    assert!(
        near(
            &turned,
            pixel_of(&turned, to_world(mount.muzzle_at(90.0, 0.0))),
            3,
            is_red
        ),
        "its muzzle where the round leaves"
    );
    assert!(
        !near(&turned, muzzle, 1, is_red),
        "the muzzle left its rest place: {:?}",
        pixel(&turned, muzzle)
    );
    assert!(
        near(&turned, ring_at, 2, is_blue),
        "the ring stays over its axis: {:?}",
        pixel(&turned, ring_at)
    );
    assert!(
        changed_near(&rest, &turned, muzzle, 45) > 150,
        "the turned mount looks different"
    );

    // Raised 30 degrees on top of that: the muzzle up where the simulation puts it.
    let raised_pose = MountPose {
        bearing_deg: 90.0,
        elevation_deg: 30.0,
    };
    r.set_mounts(poses(raised_pose));
    let raised = picture(&mut r);
    save("render-mount-raised.png", &raised);
    let up = behind_the_muzzle(&mount, 90.0, 30.0);
    assert!(
        near(&raised, pixel_of(&raised, to_world(up)), 3, is_red),
        "the barrel raised: {:?}",
        pixel(&raised, pixel_of(&raised, to_world(up)))
    );
    assert!(
        changed_near(&turned, &raised, now_at, 30) > 60,
        "the raised cradle looks different"
    );

    // The poses taken away: as the file has it again.
    r.set_mounts(BTreeMap::new());
    let again = picture(&mut r);
    assert_eq!(changed_near(&rest, &again, muzzle, 45), 0, "back at rest");
    assert_eq!(
        changed_near(&rest, &again, now_at, 45),
        0,
        "back at rest, where the turned barrel was"
    );
}
