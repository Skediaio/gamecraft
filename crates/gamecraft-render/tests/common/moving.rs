//! A yard with a vehicle and a crate that the simulation moves, for the tests and the
//! measurement of bodies with models (`tests/body_models.rs`, `tests/moving_models_bench.rs`):
//! a car whose model has its wheels' nodes, a ring mount and a rack on a socket, with a lamp,
//! a lit sign and a badge hung under it and a driver in it; a crate that glows with a lid hung
//! under it; and what stands still around them. The models are cubes built in code.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    dead_code
)]

use super::glb;
use gamecraft_math::Orientation;
use gamecraft_render::{MountPose, WheelPose, WorldRenderer, encode_png, mesh};
use gamecraft_world::attachments::{Attachment, Socket};
use gamecraft_world::{
    Body, Character, Component, Decal, Emissive, EntityDraft, EntityId, Glow, Light, Model, Shape,
    ShapeKind, Terrain, TerrainLayer, TerrainSource, World,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const CAR: &str = "models/moving-car.glb";
pub const RACK: &str = "models/moving-rack.glb";
pub const CRATE: &str = "models/moving-crate.glb";
pub const LID: &str = "models/moving-lid.glb";
pub const HOUSE: &str = "models/moving-house.glb";
pub const BADGE: &str = "decals/moving-badge.png";

const BODY: [f64; 3] = [2.0, 0.8, 4.0];
const WHEEL_XZ: [[f64; 2]; 4] = [[1.25, -1.3], [-1.25, -1.3], [1.25, 1.3], [-1.25, 1.3]];
const RADIUS: f64 = 0.35;
const SUSPENSION: f64 = 0.3;
/// How high the car's origin rides over the ground.
pub const RIDE_M: f64 = RADIUS + SUSPENSION;
const TRUNNION: [f64; 3] = [0.0, 1.1, 0.2];
const MUZZLE: [f64; 3] = [0.0, 1.1, -0.7];
/// The driver's seat, in the car's frame.
pub const DRIVER_SEAT: [f64; 3] = [-0.4, 0.1, -0.5];

/// One node of a model of cubes: a unit cube centred on the node's origin, scaled, in a
/// material, or an empty node; with its children.
pub struct Node {
    pub name: String,
    pub at: [f64; 3],
    pub scale: [f64; 3],
    pub material: Option<usize>,
    pub children: Vec<usize>,
}

impl Node {
    pub fn cube(name: &str, at: [f64; 3], scale: [f64; 3], material: usize) -> Node {
        Node {
            name: name.into(),
            at,
            scale,
            material: Some(material),
            children: Vec::new(),
        }
    }

    pub fn empty(name: &str, at: [f64; 3], children: Vec<usize>) -> Node {
        Node {
            name: name.into(),
            at,
            scale: [1.0; 3],
            material: None,
            children,
        }
    }

    pub fn over(mut self, children: Vec<usize>) -> Node {
        self.children = children;
        self
    }
}

/// A GLB of `nodes` with one material per colour.
pub fn cubes_glb(nodes: &[Node], colours: &[[f64; 3]]) -> Vec<u8> {
    let cube = mesh::unit_box();
    let mut bin: Vec<u8> = Vec::new();
    // The unit box stands on the origin: moved down half a metre, its centre is the origin.
    for p in &cube.positions {
        for v in [p[0], p[1] - 0.5, p[2]] {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let count = (bin.len() / 12) as u64;
    let below: Vec<usize> = nodes.iter().flat_map(|n| n.children.clone()).collect();
    let roots: Vec<usize> = (0..nodes.len()).filter(|i| !below.contains(i)).collect();
    let listed: Vec<Value> = nodes
        .iter()
        .map(|n| {
            let mut node = json!({"name": n.name, "translation": n.at, "scale": n.scale});
            if let Some(material) = n.material {
                node["mesh"] = json!(material);
            }
            if !n.children.is_empty() {
                node["children"] = json!(n.children);
            }
            node
        })
        .collect();
    let mut doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": roots}],
        "nodes": listed,
        "meshes": (0..colours.len()).map(|m| json!({
            "primitives": [{"attributes": {"POSITION": 0}, "material": m}]
        })).collect::<Vec<_>>(),
        "materials": colours.iter().enumerate().map(|(i, c)| json!({
            "name": format!("m{i}"),
            "pbrMetallicRoughness": {"baseColorFactor": [c[0], c[1], c[2], 1.0]}
        })).collect::<Vec<_>>(),
        "buffers": [{"byteLength": 0}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": bin.len()}],
        "accessors": [{
            "bufferView": 0, "componentType": 5126, "count": count, "type": "VEC3",
            "min": [-0.5, -0.5, -0.5], "max": [0.5, 0.5, 0.5]
        }],
    });
    let normals: Vec<f32> = cube
        .normals
        .iter()
        .flat_map(|n| n.iter().copied())
        .collect();
    let normal = glb::accessor(&mut doc, &mut bin, "VEC3", cube.normals.len(), &normals);
    let indices: Vec<u16> = cube.indices.iter().map(|&i| i as u16).collect();
    let index = glb::accessor_u16(&mut doc, &mut bin, "SCALAR", indices.len(), &indices);
    for primitive in doc["meshes"].as_array_mut().unwrap().iter_mut() {
        primitive["primitives"][0]["attributes"]["NORMAL"] = json!(normal);
        primitive["primitives"][0]["indices"] = json!(index);
    }
    doc["buffers"][0]["byteLength"] = json!(bin.len());
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// The car: a grey body, the ring (blue) at the trunnion with the cradle (red barrel, grey
/// breech) under it, and each wheel's `wheel_<i>` (red) and `hub_<i>` (blue).
pub fn car_glb() -> Vec<u8> {
    car(false)
}

/// The same car with a rim (`rim_<i>`, blue) under each wheel's node, on its outer face: a
/// part the simulation never names, which goes with the wheel over it.
pub fn car_with_rims_glb() -> Vec<u8> {
    car(true)
}

fn car(rims: bool) -> Vec<u8> {
    let mut nodes = vec![
        Node::cube("body", [0.0, BODY[1] / 2.0, 0.0], BODY, 0),
        Node::empty("ring", TRUNNION, vec![2, 3]),
        Node::cube("ring_block", [0.0, -0.14, 0.0], [0.7, 0.14, 0.7], 2),
        Node::empty("cradle", [0.0; 3], vec![4, 5]),
        Node::cube("cradle_barrel", [0.0; 3], [0.16, 0.16, 1.8], 1),
        Node::cube("cradle_breech", [0.0, 0.02, 0.75], [0.3, 0.32, 0.5], 0),
    ];
    for (index, [x, z]) in WHEEL_XZ.iter().enumerate() {
        let centre = [*x, -SUSPENSION, *z];
        let wheel = nodes.len();
        nodes.push(
            Node::cube(
                &format!("wheel_{index}"),
                centre,
                [0.4, 2.0 * RADIUS, 2.0 * RADIUS],
                1,
            )
            .over(if rims {
                vec![wheel + 1, wheel + 2]
            } else {
                vec![wheel + 1]
            }),
        );
        nodes.push(Node::cube(&format!("hub_{index}"), centre, [0.12; 3], 2));
        if rims {
            // In the wheel's own scale: proud of its outer face, off its middle, so that a
            // turn of the wheel shows.
            nodes.push(Node::cube(
                &format!("rim_{index}"),
                [0.6 * x.signum(), 0.15, 0.0],
                [0.3, 0.5, 0.3],
                2,
            ));
        }
    }
    cubes_glb(
        &nodes,
        &[[0.35, 0.35, 0.38], [0.6, 0.05, 0.03], [0.03, 0.1, 0.6]],
    )
}

/// One cube of `size` standing on its origin, in `colour`.
pub fn block_glb(size: [f64; 3], colour: [f64; 3]) -> Vec<u8> {
    cubes_glb(
        &[Node::cube("block", [0.0, size[1] / 2.0, 0.0], size, 0)],
        &[colour],
    )
}

/// A square badge: white with a red middle.
pub fn badge_png() -> Vec<u8> {
    let side = 16_u32;
    let mut px = vec![255_u8; (side * side * 4) as usize];
    for y in 4..12 {
        for x in 4..12 {
            let at = ((y * side + x) * 4) as usize;
            px[at..at + 4].copy_from_slice(&[220, 20, 20, 255]);
        }
    }
    encode_png(&px, side, side).unwrap()
}

/// Hands a renderer every file of the yard.
pub fn provide(r: &mut WorldRenderer) {
    provide_early(r);
    provide_late(r);
}

/// The files of [`provide`] but the rack on the car's socket and the crate's model.
pub fn provide_early(r: &mut WorldRenderer) {
    r.provide_asset(CAR, car_glb());
    r.provide_asset(LID, block_glb([1.1, 0.12, 1.1], [0.8, 0.75, 0.2]));
    r.provide_asset(HOUSE, block_glb([6.0, 5.0, 6.0], [0.7, 0.68, 0.62]));
    r.provide_asset(BADGE, badge_png());
}

/// The rack on the car's socket and the crate's model: the rest of [`provide`].
pub fn provide_late(r: &mut WorldRenderer) {
    r.provide_asset(RACK, block_glb([1.2, 0.3, 0.8], [0.1, 0.45, 0.12]));
    r.provide_asset(CRATE, block_glb([1.0, 1.0, 1.0], [0.55, 0.4, 0.2]));
}

/// Who is who in the yard.
pub struct Yard {
    pub car: EntityId,
    pub driver: EntityId,
    pub crate_: EntityId,
    /// A lid that stands still: it shares its model's item with the crate's lid.
    pub spare_lid: EntityId,
}

/// Bare earth, `size_m` square, in the morning (long shadows).
pub fn earth(size_m: f64, cell_m: f64) -> World {
    let mut world = World::new("moving models", 1);
    world.terrain = Some(Terrain {
        size_m,
        cell_m,
        source: TerrainSource::Flat { height_m: 0.0 },
        layers: vec![TerrainLayer {
            name: "earth".into(),
            color: [0.34, 0.26, 0.16],
            roughness: 0.9,
            material: None,
            made_of: None,
        }]
        .into(),
        ..Terrain::default()
    });
    world.environment.time_of_day_h = 9.0;
    world
}

fn sockets() -> BTreeMap<String, BTreeMap<String, Socket>> {
    BTreeMap::from([(
        CAR.to_string(),
        BTreeMap::from([(
            "rack".to_string(),
            Socket {
                position: [0.0, BODY[1], 1.4],
                rotation: [0.0, 0.0, 0.0, 1.0],
                hides: Vec::new(),
                joint: None,
                local: Default::default(),
                covers: Vec::new(),
            },
        )]),
    )])
}

/// The car at `at` (its origin [`RIDE_M`] over the ground), with what hangs under it, and its
/// driver; the crate with its lid; a spare lid and a house that stand still.
pub fn yard(world: &mut World, at: [f64; 2]) -> Yard {
    world.set_model_sockets(sockets());
    let car = world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: [at[0], RIDE_M, at[1]],
            components: vec![
                Component::Model(Model {
                    attachments: vec![Attachment::new("rack", RACK)],
                    // Seen from afar too: the far pictures look at it past the far levels.
                    draw_distance_m: Some(5000.0),
                    ..Model::of(CAR)
                }),
                serde_json::from_value(json!({"type": "body"})).unwrap(),
                serde_json::from_value(json!({
                    "type": "vehicle",
                    "wheels": WHEEL_XZ.iter().map(|[x, z]| json!({
                        "position": [*x, 0.0, *z], "radius_m": RADIUS, "suspension_m": SUSPENSION
                    })).collect::<Vec<_>>(),
                    "seats": [
                        {"id": "driver", "role": "driver", "position": DRIVER_SEAT,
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
    // A lamp on the nose, a lit sign on the roof and a badge on the side: children.
    for (name, position, component) in [
        (
            "Lamp",
            [0.0, 0.5, -2.2],
            Component::Light(Light {
                color: [1.0, 0.95, 0.85],
                intensity_cd: 600.0,
                lumens: None,
                range_m: 25.0,
                on: true,
                cone_deg: Some(50.0),
                offset_m: None,
            }),
        ),
        (
            "Sign",
            [0.0, 1.6, 1.0],
            Component::Glow(Glow::new([0.8, 0.3], [1.0, 0.4, 0.1], 6.0)),
        ),
        (
            "Badge",
            [1.02, 0.4, 0.0],
            Component::Decal(
                Decal::new(BADGE, [0.6, 0.6])
                    .at([0.0, 0.0, 0.0])
                    .facing([1.0, 0.0, 0.0]),
            ),
        ),
    ] {
        world
            .add_entity_under(
                EntityDraft {
                    name: name.into(),
                    position,
                    components: vec![component],
                    ..EntityDraft::default()
                },
                car,
            )
            .unwrap();
    }
    let driver = world
        .add_entity(EntityDraft {
            name: "Driver".into(),
            position: [
                at[0] + DRIVER_SEAT[0],
                RIDE_M + DRIVER_SEAT[1],
                at[1] + DRIVER_SEAT[2],
            ],
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let crate_ = world
        .add_entity(EntityDraft {
            name: "Crate".into(),
            position: [at[0] + 5.0, 0.0, at[1] - 3.0],
            components: vec![
                Component::Model(Model {
                    emissive: Some(Emissive {
                        color: [0.2, 0.9, 0.3],
                        strength: 2.0,
                    }),
                    ..Model::of(CRATE)
                }),
                Component::Body(Body::of_mass(40.0)),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    world
        .add_entity_under(
            EntityDraft {
                name: "Lid".into(),
                position: [0.0, 1.0, 0.0],
                components: vec![Component::Model(Model::of(LID))],
                ..EntityDraft::default()
            },
            crate_,
        )
        .unwrap();
    let spare_lid = world
        .add_entity(EntityDraft {
            name: "Spare lid".into(),
            position: [at[0] - 5.0, 0.0, at[1] - 4.0],
            components: vec![Component::Model(Model::of(LID))],
            ..EntityDraft::default()
        })
        .unwrap();
    world
        .add_entity(EntityDraft {
            name: "House".into(),
            position: [at[0] - 9.0, 0.0, at[1] - 9.0],
            components: vec![Component::Model(Model::of(HOUSE))],
            ..EntityDraft::default()
        })
        .unwrap();
    world
        .add_entity(EntityDraft {
            name: "Wall".into(),
            position: [at[0] + 8.0, 0.0, at[1] + 4.0],
            components: vec![Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [3.0, 2.0, 0.4],
                color: [0.6, 0.6, 0.62],
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    world.validate().unwrap();
    Yard {
        car,
        driver,
        crate_,
        spare_lid,
    }
}

/// Puts the car at `at` on the ground, turned `yaw_deg` and tipped `pitch_deg`, as the
/// simulation writes a body and what hangs on it at a tick; the driver goes with it in his
/// seat (the simulation places an occupant; nothing hangs him under the car).
pub fn drive(world: &mut World, yard: &Yard, at: [f64; 2], yaw_deg: f64, pitch_deg: f64) {
    drive_empty(world, yard, at, yaw_deg, pitch_deg);
    let seat = seat_in_world(at, yaw_deg);
    let driver = world.entity_mut(yard.driver).unwrap();
    driver.position = seat;
    driver.rotation_y_deg = yaw_deg;
}

/// The car alone to `at`, as [`drive`] moves it: for a yard whose driver is gone.
pub fn drive_empty(world: &mut World, yard: &Yard, at: [f64; 2], yaw_deg: f64, pitch_deg: f64) {
    world
        .place_entity_oriented(
            yard.car,
            [at[0], RIDE_M, at[1]],
            Orientation {
                yaw_deg,
                pitch_deg,
                roll_deg: 0.0,
            },
        )
        .unwrap();
}

/// Where the driver's seat is with the car at `at`, turned `yaw_deg` (a yaw turns
/// counter-clockwise seen from above; 0 faces -Z).
pub fn seat_in_world(at: [f64; 2], yaw_deg: f64) -> [f64; 3] {
    let (s, c) = yaw_deg.to_radians().sin_cos();
    let [x, y, z] = DRIVER_SEAT;
    [at[0] + c * x + s * z, RIDE_M + y, at[1] - s * x + c * z]
}

/// The crate pushed to `at`, turned: its lid with it.
pub fn push(world: &mut World, yard: &Yard, at: [f64; 2], yaw_deg: f64) {
    world
        .place_entity(yard.crate_, [at[0], 0.0, at[1]], yaw_deg)
        .unwrap();
}

/// The wheels of the car as a simulation would say after `rolled_deg` of rolling, steered.
pub fn wheels(yard: &Yard, rolled_deg: f64, steer_deg: f64) -> BTreeMap<EntityId, Vec<WheelPose>> {
    let pose = |steer: f64| WheelPose {
        suspension_m: SUSPENSION - 0.05,
        steer_deg: steer,
        spin_deg: rolled_deg.rem_euclid(360.0),
    };
    BTreeMap::from([(
        yard.car,
        vec![pose(steer_deg), pose(steer_deg), pose(0.0), pose(0.0)],
    )])
}

/// The ring turned and the cradle raised.
pub fn mounts(yard: &Yard, bearing_deg: f64) -> BTreeMap<EntityId, Vec<MountPose>> {
    BTreeMap::from([(
        yard.car,
        vec![MountPose {
            bearing_deg,
            elevation_deg: 12.0,
        }],
    )])
}
