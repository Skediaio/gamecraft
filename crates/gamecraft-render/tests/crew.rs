//! Bodies on a real GPU as a vehicle and a pack's clips have them
//! (`docs/design/animation.md`, *Hands on the vehicle*, *A sprint*): a crew seated under a roof
//! 1.153 m over its floor with the driver's hands on a wheel that turns, a gunner who stands
//! in the ring with its hands on the grips the cradle carries, and a runner at mid stride in a
//! `sprint` of its own pace. The pictures are written to `out/seat-poses-evidence/`. They skip
//! without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    dead_code
)]

mod common;

use gamecraft_engine::{GaitRun, GaitTick, GaitTrack};
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::seated::Seat;
use gamecraft_render::{
    Camera, MountPose, Picture, PictureRequest, WheelPose, WorldRenderer, encode_png, headless_gpu,
    mesh,
};
use gamecraft_sim::SeatPlace;
use gamecraft_world::{
    Component, EntityDraft, EntityId, HandParts, Model, Terrain, TerrainSource, World,
};
use glam::{DQuat, DVec3};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const BODY: &str = "characters/mannequin.glb";
const CAR: &str = "models/cabin.glb";
const CAR_AT: [f64; 3] = [0.0, 0.6, 0.0];
/// The floor and the roof's underside over the car's base: 1.153 m apart.
const FLOOR_M: f64 = 0.1;
const ROOF_M: f64 = FLOOR_M + 1.153;
const RING_AXIS: [f64; 3] = [0.0, ROOF_M + 0.05, 0.4];
const TRUNNION: [f64; 3] = [0.0, 1.5, -0.2];
const WHEEL_AT: [f64; 3] = [-0.45, 0.72, -0.72];
/// Out of the wheel towards the driver, a length of 1.
const WHEEL_AXIS: [f64; 3] = [0.0, 0.447_213_595, 0.894_427_191];
const RIM_M: f64 = 0.17;

fn mannequin() -> Vec<u8> {
    std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/characters/mannequin.glb"),
    )
    .unwrap()
}

fn renderer() -> Option<WorldRenderer> {
    match headless_gpu() {
        Ok((device, queue)) => Some(WorldRenderer::new_for_stills(device, queue)),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

/// A point on the steering wheel's rim, `deg` round from its driver's right.
fn rim(deg: f64) -> [f64; 3] {
    let (sin, cos) = deg.to_radians().sin_cos();
    let up = DVec3::from_array(WHEEL_AXIS).cross(DVec3::X);
    (DVec3::from_array(WHEEL_AT) + RIM_M * (cos * DVec3::X + sin * up)).to_array()
}

/// The cabin, open on its left side: a floor, a roof with a hole for the ring, seats, the
/// steering wheel (a rim of cubes with one bar, so its turn shows), the ring and the cradle
/// with its barrel and its two grips.
fn cabin_glb() -> Vec<u8> {
    let cube = mesh::unit_box();
    let mut bin: Vec<u8> = Vec::new();
    let mut positions = Vec::new();
    for p in &cube.positions {
        positions.extend([p[0], p[1] - 0.5, p[2]]);
    }
    let mut nodes: Vec<Value> = Vec::new();
    let mut roots: Vec<usize> = Vec::new();
    let block = |nodes: &mut Vec<Value>, m: usize, at: DVec3, size: [f64; 3]| {
        nodes.push(json!({"mesh": m, "translation": at.to_array(), "scale": size}));
        nodes.len() - 1
    };
    let v = DVec3::from_array;
    for (m, at, size) in [
        (0, [0.0, FLOOR_M - 0.05, 0.0], [1.8, 0.1, 3.4]),
        (0, [0.0, ROOF_M + 0.025, -0.8], [1.8, 0.05, 1.4]),
        (0, [0.0, ROOF_M + 0.025, 1.3], [1.8, 0.05, 0.8]),
        (0, [0.88, 0.6, 0.0], [0.04, 1.0, 3.4]),
        (0, [0.0, 0.45, -1.6], [1.8, 0.7, 0.08]),
        (2, [-0.45, FLOOR_M + 0.07, -0.2], [0.5, 0.14, 0.45]),
        (2, [0.45, FLOOR_M + 0.07, -0.2], [0.5, 0.14, 0.45]),
        (2, [-0.45, 0.6, 0.06], [0.5, 0.75, 0.06]),
        (2, [0.45, 0.6, 0.06], [0.5, 0.75, 0.06]),
    ] {
        roots.push(block(&mut nodes, m, v(at), size));
    }
    let group = |nodes: &mut Vec<Value>, name: &str, at: [f64; 3], children: Vec<usize>| {
        nodes.push(json!({"name": name, "translation": at, "children": children}));
        nodes.len() - 1
    };
    let mut parts = vec![block(&mut nodes, 1, DVec3::ZERO, [2.0 * RIM_M, 0.03, 0.03])];
    for k in 0..12 {
        let at = v(rim(30.0 * f64::from(k))) - v(WHEEL_AT);
        parts.push(block(&mut nodes, 1, at, [0.05; 3]));
    }
    roots.push(group(&mut nodes, "steering", WHEEL_AT, parts));
    let from = v(TRUNNION);
    let parts = vec![
        block(&mut nodes, 1, v([0.0, 0.0, -0.45]), [0.07, 0.07, 1.1]),
        block(&mut nodes, 1, v([-0.12, 0.0, 0.12]), [0.03, 0.14, 0.03]),
        block(&mut nodes, 1, v([0.12, 0.0, 0.12]), [0.03, 0.14, 0.03]),
        block(&mut nodes, 1, v([0.0, 0.0, 0.08]), [0.27, 0.03, 0.03]),
    ];
    let axis = v(RING_AXIS);
    let cradle = group(&mut nodes, "cradle", (from - axis).to_array(), parts);
    let mut parts = vec![
        cradle,
        block(&mut nodes, 2, v([0.0, 0.08, -0.6]), [0.06, 0.24, 0.06]),
    ];
    for (at, size) in [
        ([0.0, 0.02, -0.5], [1.1, 0.06, 0.08]),
        ([0.0, 0.02, 0.5], [1.1, 0.06, 0.08]),
        ([0.52, 0.02, 0.0], [0.08, 0.06, 1.0]),
        ([-0.52, 0.02, 0.0], [0.08, 0.06, 1.0]),
    ] {
        parts.push(block(&mut nodes, 2, v(at), size));
    }
    roots.push(group(&mut nodes, "ring", RING_AXIS, parts));
    let materials: Vec<Value> = [[0.35, 0.38, 0.33], [0.6, 0.05, 0.03], [0.05, 0.1, 0.4]]
        .iter()
        .map(|[r, g, b]| json!({"pbrMetallicRoughness": {"baseColorFactor": [r, g, b, 1.0]}}))
        .collect();
    let mut doc = json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": roots}], "nodes": nodes,
        "materials": materials,
        "buffers": [{"byteLength": 0}], "bufferViews": [], "accessors": [],
    });
    let normals: Vec<f32> = cube.normals.iter().flatten().copied().collect();
    let n = cube.positions.len();
    let position = common::glb::accessor(&mut doc, &mut bin, "VEC3", n, &positions);
    doc["accessors"][position]["min"] = json!([-0.5, -0.5, -0.5]);
    doc["accessors"][position]["max"] = json!([0.5, 0.5, 0.5]);
    let normal = common::glb::accessor(&mut doc, &mut bin, "VEC3", n, &normals);
    let indices: Vec<u16> = cube.indices.iter().map(|&i| i as u16).collect();
    let index = common::glb::accessor_u16(&mut doc, &mut bin, "SCALAR", indices.len(), &indices);
    doc["meshes"] = (0..3)
        .map(|m| {
            json!({"primitives": [{
                "attributes": {"POSITION": position, "NORMAL": normal},
                "indices": index, "material": m
            }]})
        })
        .collect();
    doc["buffers"][0]["byteLength"] = json!(bin.len());
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// The vehicle as a pack writes it: what a low cabin and a ring say of their occupants.
fn vehicle() -> Component {
    let crew = |x: f64| {
        json!({
            "position": [x, FLOOR_M, -0.35], "exit": [3.0 * x, 0.0, -0.4],
            "cushion": [x, FLOOR_M + 0.25, -0.2], "feet": [x, FLOOR_M, -0.95]
        })
    };
    let mut driver = crew(-0.45);
    driver["id"] = json!("driver");
    driver["role"] = json!("driver");
    driver["steering_wheel"] =
        json!({"at": WHEEL_AT, "axis": WHEEL_AXIS, "turn_deg": 180, "node": "steering"});
    driver["hands"] = json!({
        "left": {"at": rim(170.0), "on": "steering_wheel"},
        "right": {"at": rim(10.0), "on": "steering_wheel"}
    });
    let mut passenger = crew(0.45);
    passenger["id"] = json!("passenger");
    let gunner = json!({
        "id": "gunner", "role": "gunner", "position": [0.0, FLOOR_M, 0.4],
        "exit": [1.6, 0.0, 0.4], "posture": "stand",
        "hands": {
            "left": {"at": [-0.12, 1.5, -0.08], "on": "cradle"},
            "right": {"at": [0.12, 1.5, -0.08], "on": "cradle"}
        },
        "mount": {
            "ring": "ring", "cradle": "cradle", "trunnion": TRUNNION,
            "muzzle": [0.0, 1.5, -1.2], "ring_axis": RING_AXIS, "launcher": {}
        }
    });
    let wheels: Vec<Value> = [[-0.9, -1.2], [0.9, -1.2], [-0.9, 1.2], [0.9, 1.2]]
        .map(|[x, z]| json!({"position": [x, 0.0, z], "steer": z < 0.0}))
        .into();
    serde_json::from_value(json!({
        "type": "vehicle", "wheels": wheels, "max_steer_deg": 40,
        "seats": [driver, passenger, gunner]
    }))
    .unwrap()
}

fn yard() -> World {
    let mut world = World::new("yard", 1);
    let source = TerrainSource::Flat { height_m: 0.0 };
    world.terrain = Some(Terrain::new(64.0, 1.0, source));
    world.environment.time_of_day_h = 14.0;
    world.environment.wind_speed_mps = 0.0;
    world.environment.cloud_cover = 1.0;
    world
}

fn person(world: &mut World, at: [f64; 3], yaw_deg: f64) -> EntityId {
    let character = serde_json::from_value(json!({"type": "character"})).unwrap();
    world
        .add_entity(EntityDraft {
            position: at,
            rotation_y_deg: yaw_deg,
            components: vec![Component::Model(Model::of(BODY)), character],
            ..EntityDraft::default()
        })
        .unwrap()
}

fn still(r: &mut WorldRenderer, camera: Camera, name: &str) -> Picture {
    let p = r
        .render(&PictureRequest {
            width: 1280,
            height: 720,
            camera,
            time_s: 0.0,
            shadow_filter: None,
            exposure: None,
        })
        .unwrap();
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR")
        .map_or_else(
            || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out"),
            std::path::PathBuf::from,
        )
        .join("seat-poses-evidence");
    std::fs::create_dir_all(&dir).unwrap();
    let png = encode_png(&p.rgba, p.width, p.height).unwrap();
    std::fs::write(dir.join(name), png).unwrap();
    p
}

/// How many pixels of two pictures differ.
fn differing(a: &Picture, b: &Picture) -> usize {
    let pairs = a.rgba.chunks(4).zip(b.rgba.chunks(4));
    pairs.filter(|(a, b)| a != b).count()
}

/// The crew sits in the cabin and the gunner stands in the ring, from the vehicle's open
/// side; then the wheels are steered and the ring turned, and the hands go along.
#[test]
fn a_crew_in_a_low_cabin_and_a_gunner_who_stands_in_the_ring() {
    let Some(mut r) = renderer() else { return };
    r.provide_asset(BODY, mannequin());
    r.provide_asset(CAR, cabin_glb());
    let side = Camera {
        position: [-4.6, 1.9, -0.5],
        target: [0.0, 1.45, -0.1],
        fov_y_deg: 42.0,
    };
    let front = Camera {
        position: [-2.6, 2.6, -3.4],
        target: [-0.1, 1.55, -0.2],
        fov_y_deg: 42.0,
    };
    let mut pictures = Vec::new();
    for (name, camera, bearing_deg, steer_deg) in [
        ("low-cabin.png", side, 0.0, 0.0),
        ("ring-gunner.png", front, 0.0, 0.0),
        ("ring-gunner-turned.png", front, 50.0, 14.0),
    ] {
        let mut world = yard();
        let car = world
            .add_entity(EntityDraft {
                position: CAR_AT,
                components: vec![
                    Component::Model(Model::of(CAR)),
                    serde_json::from_value(json!({"type": "body"})).unwrap(),
                    vehicle(),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        let seats = world.entity(car).unwrap().vehicle().unwrap().seats.clone();
        let elevation_deg = if bearing_deg == 0.0 { 0.0 } else { 12.0 };
        let mut bodies = BTreeMap::new();
        for (index, seat) in seats.iter().enumerate() {
            let own = seat
                .mount
                .as_ref()
                .map_or([0.0; 2], |_| [bearing_deg, elevation_deg]);
            let parts = HandParts {
                bearing_deg: own[0],
                elevation_deg: own[1],
                steering_deg: seat
                    .steering_wheel
                    .as_ref()
                    .map_or(0.0, |w| w.turned_deg(steer_deg, 40.0)),
            };
            let base = DVec3::from_array(CAR_AT) + DVec3::from_array(seat.position);
            let id = person(&mut world, base.to_array(), own[0]);
            let back = DQuat::from_rotation_y(-own[0].to_radians());
            let hand = |p: gamecraft_world::HandPoint| {
                let at = p.now(seat.mount.as_ref(), seat.steering_wheel.as_ref(), &parts);
                let from = DVec3::from_array(at) - DVec3::from_array(seat.position);
                (back * from).to_array()
            };
            let hands = seat.hands.unwrap_or_default();
            bodies.insert(
                id,
                BodyMotion {
                    seat: Seat::of(Some((seat.role == "driver", seat.stands(), seat.fit()))),
                    place: Some(SeatPlace {
                        vehicle: car,
                        index,
                        hands: [hands.left.map(hand), hands.right.map(hand)],
                    }),
                    ..BodyMotion::default()
                },
            );
        }
        world.validate().unwrap();
        let hf = world.terrain.as_ref().unwrap().build().unwrap();
        assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new(), "{name}");
        r.set_bodies(bodies);
        let wheel = |steer: bool| WheelPose {
            suspension_m: 0.3,
            steer_deg: if steer { steer_deg } else { 0.0 },
            spin_deg: 0.0,
        };
        let wheels = vec![wheel(true), wheel(true), wheel(false), wheel(false)];
        r.set_wheels(BTreeMap::from([(car, wheels)]));
        let mount = MountPose {
            bearing_deg,
            elevation_deg,
        };
        r.set_mounts(BTreeMap::from([(car, vec![mount])]));
        pictures.push(still(&mut r, camera, name));
    }
    assert!(differing(&pictures[1], &pictures[2]) > 5000);
}

/// The mannequin with its `run` once more as `sprint`, played through in 5/7 of the time, so
/// at 7 m/s where the run is at 5.
fn sprinter() -> Vec<u8> {
    let bytes = mannequin();
    let (text, bin) = gamecraft_project::model::split_glb(&bytes).unwrap();
    let mut doc: Value = serde_json::from_slice(text).unwrap();
    let mut bin = bin.unwrap().to_vec();
    let mut clip = doc["animations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "run")
        .unwrap()
        .clone();
    let old = clip["samplers"][0]["input"].as_u64().unwrap() as usize;
    let accessor = doc["accessors"][old].clone();
    let view = &doc["bufferViews"][accessor["bufferView"].as_u64().unwrap() as usize];
    let from = view["byteOffset"].as_u64().unwrap() as usize;
    let count = accessor["count"].as_u64().unwrap() as usize;
    let times: Vec<f32> = bin[from..from + 4 * count]
        .chunks(4)
        .map(|b| f32::from_le_bytes(b.try_into().unwrap()) * 5.0 / 7.0)
        .collect();
    let input = common::glb::accessor(&mut doc, &mut bin, "SCALAR", count, &times);
    doc["accessors"][input]["min"] = json!([times[0]]);
    doc["accessors"][input]["max"] = json!([times[count - 1]]);
    clip["name"] = json!("sprint");
    clip["extras"] = json!({"gamecraft": {"speed_mps": 7.0, "loop": true}});
    for sampler in clip["samplers"].as_array_mut().unwrap() {
        assert_eq!(
            sampler["input"],
            json!(old),
            "one list of times in the clip"
        );
        sampler["input"] = json!(input);
    }
    doc["animations"].as_array_mut().unwrap().push(clip);
    doc["buffers"][0]["byteLength"] = json!(bin.len());
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// A body that runs at 7 m/s plays the pack's `sprint` at its own pace; one at 3 m/s runs.
#[test]
fn a_runner_at_mid_stride_of_its_sprint() {
    let Some(mut r) = renderer() else { return };
    r.provide_asset(BODY, sprinter());
    let mut world = yard();
    let id = person(&mut world, [0.0; 3], 0.0);
    let hf = world.terrain.as_ref().unwrap().build().unwrap();
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    let camera = Camera {
        position: [3.6, 1.1, 0.0],
        target: [0.0, 0.95, 0.0],
        fov_y_deg: 42.0,
    };
    let mut at = |speed: f64, name: &str| {
        let body = BodyMotion {
            velocity: [0.0, 0.0, -speed],
            run: true,
            ..BodyMotion::default()
        };
        // Long enough for the state to be blended in, ending with the legs far apart.
        let ticks = 105;
        let mut track = GaitTrack::default();
        track.runs.push_back(GaitRun {
            tick: GaitTick {
                velocity: body.velocity.map(|v| v as f32),
                yaw_deg: 0.0,
                upright: 1.0,
                lean: 0.0,
                grounded: true,
                run: true,
                aiming: false,
                seated: false,
                swimming: false,
                under_water: false,
                carrying: false,
                dragging: false,
                down: false,
                dead: false,
            },
            ticks,
        });
        r.set_bodies(BTreeMap::from([(id, body)]));
        r.set_gaits(Some((
            f64::from(ticks) / 60.0,
            BTreeMap::from([(id, track)]),
        )));
        let p = still(&mut r, camera, name);
        (p, format!("{:?}", r.locomotion_of(id)))
    };
    let (fast, layers) = at(7.0, "sprint-mid-stride.png");
    assert!(layers.contains("sprint"), "{layers}");
    let (slow, layers) = at(3.0, "run-mid-stride.png");
    assert!(!layers.contains("sprint"), "{layers}");
    assert!(differing(&fast, &slow) > 1000);
}
