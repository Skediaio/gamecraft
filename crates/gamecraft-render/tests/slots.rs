//! The weapons a character carries in slots on a real GPU (`weapons`,
//! `docs/design/held-weapon.md`, *Carried in slots*): a soldier with two slots, a rifle and a
//! sidearm, each with a model and the sockets of the soldier's model it is held at and stowed
//! on. Through the soldier's eyes the model of the slot in its hands is drawn on the held frame
//! (at the hip, lower right; aimed, on its sight), and nothing of the other slot, which is at
//! its stowed socket behind the eye. From outside, the slot in the hands is at its `held_socket`
//! and the other at its `stowed_socket`; after a switch the other way round. Over a switch the
//! held model is lowered: the slot put away drops out of the view over the first half, the slot
//! drawn rises into it over the second. The sight and the muzzle the renderer reports are those
//! of the slot in the hands: the sidearm's red dot is the middle of the view when it is aimed,
//! the rifle's iron sights are not, and their muzzles are not at the same place. A character
//! with a plain `launcher` and the rifle mounted on its model draws exactly as before
//! (`tests/held.rs`'s numbers). A slot without a `model` draws nothing. The pictures are
//! written to `out/render-slots-*.png`. The GPU tests skip without an adapter (and fail with
//! `GAMECRAFT_REQUIRE_GPU=1`). The models are built in the test.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_math::{DVec3, deg_to_rad};
use gamecraft_render::held::{AIM_FOV_SHARE, Hands, Held, Switch, fov_deg};
use gamecraft_render::{
    Camera, HeldPart, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu,
};
use gamecraft_world::attachments::{Attachment, Socket};
use gamecraft_world::held::HeldModels;
use gamecraft_world::{
    Component, EntityDraft, Launcher, Model, Terrain, TerrainSource, WeaponSlot, Weapons, World,
};
use serde_json::{Value, json};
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
    let mut world = World::new("range", 1);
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

/// One node of a test model: a unit cube scaled, moved and turned, in a colour; without a
/// colour it is an empty node (a socket).
struct Part {
    name: &'static str,
    /// The centre in x and z, the base in y, metres.
    at: [f64; 3],
    /// The node's turn, `[x, y, z, w]`.
    turn: Option<[f64; 4]>,
    size: Option<[f64; 3]>,
    color: Option<[f64; 3]>,
    extras: Option<Value>,
}

impl Part {
    fn cube(name: &'static str, at: [f64; 3], size: [f64; 3], color: [f64; 3]) -> Part {
        Part {
            name,
            at,
            turn: None,
            size: Some(size),
            color: Some(color),
            extras: None,
        }
    }

    fn empty(name: &'static str, at: [f64; 3]) -> Part {
        Part {
            name,
            at,
            turn: None,
            size: None,
            color: None,
            extras: None,
        }
    }

    fn turned(mut self, turn: [f64; 4]) -> Part {
        self.turn = Some(turn);
        self
    }

    fn extras(mut self, extras: Value) -> Part {
        self.extras = Some(extras);
        self
    }
}

const BODY: [f64; 3] = [0.25, 0.35, 0.2];
const GUN: [f64; 3] = [0.16, 0.16, 0.17];
const SIDEARM: [f64; 3] = [0.5, 0.1, 0.08];
const LENS: [f64; 3] = [0.8, 0.04, 0.03];

/// A quarter turn about X, as `[x, y, z, w]`: a model mounted with it has its forward up.
const UP: [f64; 4] = [
    std::f64::consts::FRAC_1_SQRT_2,
    0.0,
    0.0,
    std::f64::consts::FRAC_1_SQRT_2,
];
/// The other quarter turn about X: a model mounted with it has its forward down.
const DOWN: [f64; 4] = [
    -std::f64::consts::FRAC_1_SQRT_2,
    0.0,
    0.0,
    std::f64::consts::FRAC_1_SQRT_2,
];

/// A soldier 1.8 m tall facing -Z, with the sockets its weapons name: `rifle` at its chest
/// (the frame of `tests/held.rs`'s soldier), `back` between the shoulder blades where a rifle
/// goes muzzle up, `hip` on its right hip where a sidearm goes muzzle down, and `hands` in
/// front of its chest, to the right, where a sidearm is held pointing ahead.
fn soldier() -> Vec<u8> {
    glb(&[
        Part::cube("body", [0.0, 0.0, 0.0], [0.5, 1.8, 0.3], BODY),
        Part::empty("socket_rifle", [0.0, 1.5, -0.1]),
        Part::empty("socket_back", [-0.08, 1.55, 0.19]).turned(UP),
        Part::empty("socket_hip", [0.30, 0.95, 0.02]).turned(DOWN),
        Part::empty("socket_hands", [0.12, 1.25, -0.3]),
    ])
}

/// The rifle of `tests/held.rs`: a receiver, a rear sight whose point is the sight, a barrel, a
/// stock, `socket_muzzle` on the bore, and the hold its receiver declares.
fn rifle() -> Vec<u8> {
    glb(&[
        Part::cube("receiver", [0.0, 0.017, -0.1], [0.05, 0.07, 0.5], GUN).extras(json!({
            "gamecraft": {"hold": {"hip_deg": [0.0, 2.0, 4.0], "sight": "rear_sight_point"}}
        })),
        Part::cube("rear_sight", [0.0, 0.06, 0.19], [0.02, 0.055, 0.01], GUN),
        Part::empty("rear_sight_point", [0.0, 0.10, 0.19]),
        Part::cube("barrel", [0.0, 0.042, -0.425], [0.02, 0.02, 0.15], GUN),
        Part::cube("stock", [0.0, 0.02, 0.205], [0.04, 0.05, 0.11], GUN),
        Part::empty("socket_muzzle", [0.0, 0.052, -0.5033]),
    ])
}

/// A sidearm with a red dot on its slide: a grip under the origin, a slide 170 mm long ahead of
/// and behind it whose top is 35 mm up, a red window 20 mm square on the sight line at the
/// origin declaring the reticle (its node is the sight), and `socket_muzzle` on the bore at
/// 18 mm. The slide declares the hold: at the hip it sits 12 cm right, 18 cm under and 28 cm
/// ahead of the eye.
fn sidearm() -> Vec<u8> {
    glb_with_clips(
        &[
            Part::cube("grip", [0.0, -0.1, 0.012], [0.03, 0.1, 0.045], GUN),
            Part::cube("slide", [0.0, 0.0, -0.07], [0.03, 0.035, 0.17], SIDEARM).extras(json!({
                "gamecraft": {"hold": {"hip_m": [0.12, -0.18, -0.28], "hip_deg": [0.0, 2.0, 6.0],
                                        "sight": "sight"}}
            })),
            Part::empty("sight", [0.0, 0.035, 0.0]).extras(json!({
                "gamecraft": {"reticle": {"shape": "dot", "radius_moa": 2, "aperture_m": 0.012}}
            })),
            Part::cube("window", [0.0, 0.035, 0.0], [0.02, 0.02, 0.002], LENS),
            Part::empty("socket_muzzle", [0.0, 0.018, -0.156]),
        ],
        &[
            ("holster", [0.0, 0.0, -0.07], [0.08, 0.0, -0.07]),
            ("draw", [0.0, 0.0, -0.07], [-0.08, 0.0, -0.07]),
            ("slide_open", [0.0, 0.0, -0.07], [0.0, 0.08, -0.07]),
        ],
    )
}

fn parented_sidearm(animated: bool) -> Vec<u8> {
    glb_parented_clips(
        &[
            Part::empty("slide_parent", [0.0, 0.0, 0.0]),
            Part::cube("slide", [0.0, 0.0, -0.07], [0.03, 0.035, 0.17], SIDEARM),
        ],
        &[
            (
                "holster",
                "slide_parent",
                [0.0, 0.0, 0.0],
                [if animated { 0.08 } else { 0.0 }, 0.0, 0.0],
            ),
            ("slide_open", "slide", [0.0, 0.0, -0.07], [0.0, 0.08, -0.07]),
        ],
        Some(("slide_parent", "slide")),
    )
}

/// The 36 corners of a box standing on the origin, 1 m on each side and centred on x and z.
fn cube() -> Vec<[f32; 3]> {
    let mut out = Vec::new();
    for (axis, sign) in [(0, 0.0), (0, 1.0), (1, 0.0), (1, 1.0), (2, 0.0), (2, 1.0)] {
        let (a, b) = match axis {
            0 => (1, 2),
            1 => (2, 0),
            _ => (0, 1),
        };
        let corner = |u: f32, v: f32| {
            let mut p = [0.0; 3];
            p[axis] = sign;
            p[a] = u;
            p[b] = v;
            p
        };
        let (c00, c10, c11, c01) = (
            corner(0.0, 0.0),
            corner(1.0, 0.0),
            corner(1.0, 1.0),
            corner(0.0, 1.0),
        );
        let quad = if sign == 1.0 {
            [c00, c10, c11, c00, c11, c01]
        } else {
            [c00, c11, c10, c00, c01, c11]
        };
        out.extend(quad);
    }
    out.iter_mut().for_each(|p| {
        p[0] -= 0.5;
        p[2] -= 0.5;
    });
    out
}

/// The GLB of the parts: one mesh and one material per cube (its POSITION data only), the
/// empty nodes as they are, with each node's `extras`.
fn glb(parts: &[Part]) -> Vec<u8> {
    glb_with_clips(parts, &[])
}

fn glb_with_clips(parts: &[Part], clips: &[(&str, [f32; 3], [f32; 3])]) -> Vec<u8> {
    let clips: Vec<_> = clips
        .iter()
        .map(|(name, start, end)| (*name, "slide", *start, *end))
        .collect();
    glb_parented_clips(parts, &clips, None)
}

fn glb_parented_clips(
    parts: &[Part],
    clips: &[(&str, &str, [f32; 3], [f32; 3])],
    parent: Option<(&str, &str)>,
) -> Vec<u8> {
    let corners = cube();
    let mut bin: Vec<u8> = Vec::new();
    for p in &corners {
        for v in p {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let count = corners.len();
    let mut materials = Vec::new();
    let mut meshes = Vec::new();
    let mut nodes = Vec::new();
    for p in parts {
        let mut node = serde_json::json!({"name": p.name, "translation": p.at});
        if let Some(turn) = p.turn {
            node["rotation"] = serde_json::json!(turn);
        }
        if let Some(size) = p.size {
            node["scale"] = serde_json::json!(size);
            let color = p.color.unwrap();
            let material = materials.len();
            materials.push(serde_json::json!({
                "name": format!("m{material}"),
                "pbrMetallicRoughness": {
                    "baseColorFactor": [color[0], color[1], color[2], 1.0],
                    "metallicFactor": 0.0,
                    "roughnessFactor": 0.9,
                },
            }));
            meshes.push(serde_json::json!({"primitives": [{
                "attributes": {"POSITION": 0}, "material": material}]}));
            node["mesh"] = serde_json::json!(meshes.len() - 1);
        }
        if let Some(extras) = &p.extras {
            node["extras"] = extras.clone();
        }
        nodes.push(node);
    }
    let mut views = vec![json!({"buffer": 0, "byteOffset": 0, "byteLength": bin.len()})];
    let mut accessors = vec![
        json!({"bufferView": 0, "componentType": 5126, "count": count,
        "type": "VEC3", "min": [-0.5, 0.0, -0.5], "max": [0.5, 1.0, 0.5]}),
    ];
    let mut animations = Vec::new();
    for (name, target, start, end) in clips {
        let time_view = views.len();
        let time_offset = bin.len();
        for value in [0.0_f32, 1.0] {
            bin.extend_from_slice(&value.to_le_bytes());
        }
        views.push(json!({"buffer": 0, "byteOffset": time_offset, "byteLength": 8}));
        let time_accessor = accessors.len();
        accessors.push(
            json!({"bufferView": time_view, "componentType": 5126, "count": 2,
            "type": "SCALAR", "min": [0.0], "max": [1.0]}),
        );
        let value_view = views.len();
        let value_offset = bin.len();
        for value in start.iter().chain(end.iter()) {
            bin.extend_from_slice(&value.to_le_bytes());
        }
        views.push(json!({"buffer": 0, "byteOffset": value_offset, "byteLength": 24}));
        let value_accessor = accessors.len();
        accessors.push(json!({"bufferView": value_view, "componentType": 5126,
            "count": 2, "type": "VEC3"}));
        let node = parts.iter().position(|part| part.name == *target).unwrap();
        animations.push(json!({"name": name, "samplers": [{"input": time_accessor,
            "output": value_accessor, "interpolation": "LINEAR"}],
            "channels": [{"sampler": 0, "target": {"node": node, "path": "translation"}}]}));
    }
    let mut roots: Vec<_> = (0..nodes.len()).collect();
    if let Some((parent, child)) = parent {
        let parent = parts.iter().position(|part| part.name == parent).unwrap();
        let child = parts.iter().position(|part| part.name == child).unwrap();
        nodes[parent]["children"] = json!([child]);
        roots.retain(|&node| node != child);
    }
    let doc = serde_json::json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": roots}],
        "nodes": nodes,
        "meshes": meshes,
        "materials": materials,
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": views,
        "accessors": accessors,
        "animations": animations,
    });
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

type ModelFile = (&'static str, fn() -> Vec<u8>);
const FILES: [ModelFile; 3] = [
    ("models/soldier.glb", soldier),
    ("models/rifle.glb", rifle),
    ("models/sidearm.glb", sidearm),
];

/// What the host measures in the models: their sockets, and what the rifle and the sidearm
/// declare for the first person.
fn measure() -> (BTreeMap<String, BTreeMap<String, Socket>>, HeldModels) {
    let mut sockets = BTreeMap::new();
    let mut held = HeldModels::new();
    for (path, bytes) in FILES {
        let summary = gamecraft_project::inspect(&bytes(), &|_: &str| None).unwrap();
        assert!(
            summary.warnings().is_empty(),
            "{path}: {:?}",
            summary.warnings()
        );
        sockets.insert(path.to_string(), summary.sockets.clone());
        if path.contains("soldier") {
            assert!(summary.held.is_empty(), "{path}: a body declares no hold");
        } else {
            assert!(!summary.held.is_empty(), "{path} declares no hold");
            held.insert(path.to_string(), summary.held);
        }
    }
    (sockets, held)
}

/// What the soldier carries.
#[derive(Clone, Copy, PartialEq)]
enum Carry {
    /// The two slots with no models: the body alone, where the weapons would be.
    Bare,
    /// The two slots with their models, the slot `active` in its hands.
    Slots(usize),
    /// A plain `launcher` with the rifle mounted on its chest, as before slots.
    Mounted,
}

/// A world with one soldier at the origin facing -Z carrying `carry`, and the ground.
fn world(carry: Carry) -> (World, gamecraft_world::HeightField) {
    let (mut world, hf) = flat();
    let (sockets, held) = measure();
    world.set_model_sockets(sockets);
    world.set_model_holds(held);
    let slot = |name: &str, model: Option<&str>, at: &str, stowed: &str| WeaponSlot {
        name: name.to_owned(),
        launcher: Launcher::default(),
        model: model.map(str::to_owned),
        held_socket: Some(at.to_owned()),
        stowed_socket: Some(stowed.to_owned()),
        switch_s: WeaponSlot::DEFAULT_SWITCH_S,
    };
    let (model, weapons, launcher) = match carry {
        Carry::Bare => (
            Model::of("models/soldier.glb"),
            Some(Weapons {
                slots: vec![
                    slot("rifle", None, "rifle", "back"),
                    slot("sidearm", None, "hands", "hip"),
                ],
                active: 0,
            }),
            None,
        ),
        Carry::Slots(active) => (
            Model::of("models/soldier.glb"),
            Some(Weapons {
                slots: vec![
                    slot("rifle", Some("models/rifle.glb"), "rifle", "back"),
                    slot("sidearm", Some("models/sidearm.glb"), "hands", "hip"),
                ],
                active,
            }),
            None,
        ),
        Carry::Mounted => (
            Model {
                attachments: vec![Attachment::new("rifle", "models/rifle.glb")],
                ..Model::of("models/soldier.glb")
            },
            None,
            Some(Launcher::default()),
        ),
    };
    let mut components = vec![
        Component::Character(gamecraft_world::Character {
            eye_height_m: 1.65,
            ..Default::default()
        }),
        Component::Model(model),
    ];
    components.extend(launcher.map(Component::Launcher));
    components.extend(weapons.map(Component::Weapons));
    world
        .add_entity(EntityDraft {
            name: "Walker".into(),
            position: [0.0, 0.0, 0.0],
            components,
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf)
}

/// The view through the soldier's eyes, level, aimed or not.
fn eyes(aiming: bool) -> Camera {
    Camera {
        position: [0.0, 1.65, 0.0],
        target: [0.0, 1.65, -10.0],
        fov_y_deg: if aiming {
            fov_deg(70.0, AIM_FOV_SHARE)
        } else {
            70.0
        },
    }
}

/// A view of the soldier from its right side, 3.6 m away, looking at its chest.
fn side() -> Camera {
    Camera {
        position: [3.6, 1.4, -0.6],
        target: [0.0, 1.15, 0.0],
        fov_y_deg: 50.0,
    }
}

const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;

fn shoot(r: &mut WorldRenderer, camera: Camera) -> Picture {
    r.render(&PictureRequest {
        width: WIDTH,
        height: HEIGHT,
        camera,
        time_s: 0.0,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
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

/// The colour of the pixel at (`x`, `y`), 0 to 1.
fn pixel(p: &Picture, x: u32, y: u32) -> [f64; 3] {
    let i = ((y * p.width + x) * 4) as usize;
    [p.rgba[i], p.rgba[i + 1], p.rgba[i + 2]].map(|v| f64::from(v) / 255.0)
}

fn close(a: [f64; 3], b: [f64; 3], tolerance: f64) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tolerance)
}

/// How many pixels of a rectangle differ from the other picture by more than a twentieth.
fn changed(a: &Picture, b: &Picture, x0: u32, y0: u32, x1: u32, y1: u32) -> u32 {
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            if !close(pixel(a, x, y), pixel(b, x, y), 0.05) {
                n += 1;
            }
        }
    }
    n
}

/// The mean row of the pixels of a rectangle that differ from the other picture, from the top
/// edge; `None` when none does.
fn centroid_y(a: &Picture, b: &Picture, x0: u32, y0: u32, x1: u32, y1: u32) -> Option<f64> {
    let (mut n, mut sum) = (0u32, 0f64);
    for y in y0..y1 {
        for x in x0..x1 {
            if !close(pixel(a, x, y), pixel(b, x, y), 0.05) {
                n += 1;
                sum += f64::from(y);
            }
        }
    }
    (n > 0).then(|| sum / f64::from(n))
}

/// Where a point of the world falls in a picture that `camera` takes over WIDTH x HEIGHT:
/// pixels from the top left corner.
fn projected(camera: &Camera, p: [f64; 3]) -> (f64, f64) {
    let eye = DVec3::from_array(camera.position);
    let forward = (DVec3::from_array(camera.target) - eye).normalize();
    let right = forward.cross(DVec3::Y).normalize();
    let up = right.cross(forward);
    let d = DVec3::from_array(p) - eye;
    let (ahead, side, above) = (d.dot(forward), d.dot(right), d.dot(up));
    let tan_v = deg_to_rad(camera.fov_y_deg / 2.0).tan();
    let tan_h = tan_v * f64::from(WIDTH) / f64::from(HEIGHT);
    (
        (side / ahead / tan_h + 1.0) * 0.5 * f64::from(WIDTH),
        (1.0 - above / ahead / tan_v) * 0.5 * f64::from(HEIGHT),
    )
}

/// The rectangle round the two points of the world, `pad` pixels about them, cut to the
/// picture.
fn region(camera: &Camera, from: [f64; 3], to: [f64; 3], pad: f64) -> (u32, u32, u32, u32) {
    let (xa, ya) = projected(camera, from);
    let (xb, yb) = projected(camera, to);
    let (x0, x1) = (xa.min(xb) - pad, xa.max(xb) + pad);
    let (y0, y1) = (ya.min(yb) - pad, ya.max(yb) + pad);
    (
        x0.clamp(0.0, f64::from(WIDTH)) as u32,
        y0.clamp(0.0, f64::from(HEIGHT)) as u32,
        x1.clamp(0.0, f64::from(WIDTH)).ceil() as u32,
        y1.clamp(0.0, f64::from(HEIGHT)).ceil() as u32,
    )
}

/// Where the soldier's sockets are in the world, and the far end of the model at each: the
/// rifle held at the chest reaches 50 cm ahead, on the back 50 cm up; the sidearm held in the
/// hands reaches 16 cm ahead, on the hip 16 cm down.
const CHEST: [f64; 3] = [0.0, 1.5, -0.1];
const BACK: [f64; 3] = [-0.08, 1.55, 0.19];
const HIP: [f64; 3] = [0.30, 0.95, 0.02];
const HANDS: [f64; 3] = [0.12, 1.25, -0.3];

/// The picture of `carry` from `camera`, after the renderer followed the soldier and hid its
/// body or not (`hidden`), with `held` in its hands.
fn show(
    r: &mut WorldRenderer,
    carry: Carry,
    hidden: bool,
    held: Option<Held>,
    camera: Camera,
) -> Picture {
    let (world, hf) = world(carry);
    let walker = world.entities().next().unwrap().id;
    r.set_followed_character(Some(walker));
    r.set_hidden_character(hidden.then_some(walker));
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    r.set_held(held);
    shoot(r, camera)
}

#[test]
fn the_slot_in_the_hands_is_held_and_the_other_is_stowed_at_its_socket() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }
    let (cx, cy) = (WIDTH / 2, HEIGHT / 2);

    // Through the soldier's eyes, the rifle in its hands at the hip: the middle of the view
    // is free and the weapon is lower right, as a mounted rifle is (tests/held.rs).
    let free = show(&mut r, Carry::Bare, true, None, eyes(false));
    save("render-slots-first-free.png", &free);
    let rifle = show(&mut r, Carry::Slots(0), true, Some(Held::HIP), eyes(false));
    save("render-slots-first-rifle.png", &rifle);
    assert!(
        close(pixel(&rifle, cx, cy), pixel(&free, cx, cy), 0.02),
        "the middle of the view is free at the hip: {:?}",
        pixel(&rifle, cx, cy)
    );
    let rifle_px = changed(&rifle, &free, cx, cy, WIDTH, HEIGHT);
    println!("first-person rifle: {rifle_px} changed pixels");
    assert!(
        rifle_px > 3000,
        "the rifle is held, lower right: {rifle_px}"
    );
    assert_eq!(
        changed(&rifle, &free, 0, 0, cx, cy),
        0,
        "nothing of it upper left"
    );

    // The sidearm in its hands: lower right too, and less of it (it is the smaller weapon).
    let sidearm = show(&mut r, Carry::Slots(1), true, Some(Held::HIP), eyes(false));
    save("render-slots-first-sidearm.png", &sidearm);
    let sidearm_px = changed(&sidearm, &free, cx, cy, WIDTH, HEIGHT);
    println!("first-person sidearm: {sidearm_px} changed pixels");
    assert!(
        sidearm_px > 200 && sidearm_px < rifle_px / 2,
        "the sidearm is held, lower right, and is the smaller: {sidearm_px} against the \
         rifle's {rifle_px}"
    );
    assert_eq!(
        changed(&sidearm, &free, 0, 0, cx, cy),
        0,
        "nothing of it upper left"
    );

    // From the right side: the rifle in the hands is at the chest and the sidearm on the hip,
    // pointing down.
    let bare = show(&mut r, Carry::Bare, false, None, side());
    save("render-slots-outside-bare.png", &bare);
    let view = side();
    let chest = region(&view, CHEST, [CHEST[0], CHEST[1], CHEST[2] - 0.5], 20.0);
    let back = region(&view, BACK, [BACK[0], BACK[1] + 0.5, BACK[2]], 20.0);
    let hip = region(&view, HIP, [HIP[0], HIP[1] - 0.16, HIP[2]], 20.0);
    let hands = region(&view, HANDS, [HANDS[0], HANDS[1], HANDS[2] - 0.16], 20.0);
    let rifle_out = show(&mut r, Carry::Slots(0), false, None, view);
    save("render-slots-outside-rifle.png", &rifle_out);
    println!(
        "rifle held: chest {}, hip {}",
        changed(&rifle_out, &bare, chest.0, chest.1, chest.2, chest.3),
        changed(&rifle_out, &bare, hip.0, hip.1, hip.2, hip.3)
    );
    assert!(
        changed(&rifle_out, &bare, chest.0, chest.1, chest.2, chest.3) > 150,
        "the rifle is at the chest"
    );
    assert!(
        changed(&rifle_out, &bare, hip.0, hip.1, hip.2, hip.3) > 30,
        "the sidearm is on the hip: {} pixels",
        changed(&rifle_out, &bare, hip.0, hip.1, hip.2, hip.3)
    );
    assert_eq!(
        changed(&rifle_out, &bare, hands.0, hands.1, hands.2, hands.3),
        0,
        "nothing in the hands' place"
    );

    // After a switch the other way round: the sidearm in the hands, ahead of the chest, and
    // the rifle on the back, muzzle up.
    let sidearm_out = show(&mut r, Carry::Slots(1), false, None, view);
    save("render-slots-outside-sidearm.png", &sidearm_out);
    println!(
        "sidearm held: hands {}, back {}",
        changed(&sidearm_out, &bare, hands.0, hands.1, hands.2, hands.3),
        changed(&sidearm_out, &bare, back.0, back.1, back.2, back.3)
    );
    assert!(
        changed(&sidearm_out, &bare, hands.0, hands.1, hands.2, hands.3) > 30,
        "the sidearm is in the hands"
    );
    assert!(
        changed(&sidearm_out, &bare, back.0, back.1, back.2, back.3) > 100,
        "the rifle is on the back"
    );
    assert_eq!(
        changed(&sidearm_out, &bare, hip.0, hip.1, hip.2, hip.3),
        0,
        "the hip is empty"
    );
}

#[test]
fn a_plain_launcher_with_the_rifle_mounted_draws_as_before() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }

    let (cx, cy) = (WIDTH / 2, HEIGHT / 2);
    // The numbers of tests/held.rs's first picture, on the same soldier and rifle.
    let free = show(&mut r, Carry::Bare, true, None, eyes(false));
    let hip = show(&mut r, Carry::Mounted, true, Some(Held::HIP), eyes(false));
    save("render-slots-mounted-hip.png", &hip);
    assert!(close(pixel(&hip, cx, cy), pixel(&free, cx, cy), 0.02));
    let hip_px = changed(&hip, &free, cx, cy, WIDTH, HEIGHT);
    println!("plain launcher mounted rifle: {hip_px} changed pixels");
    assert!(hip_px > 3000);
    assert_eq!(changed(&hip, &free, 0, 0, cx, cy), 0);
    let irons = show(
        &mut r,
        Carry::Mounted,
        true,
        Some(Held::settled(true)),
        eyes(true),
    );
    save("render-slots-mounted-aim.png", &irons);
    let under = pixel(&irons, cx, cy + 6);
    assert!(under[2] < under[0] + 0.03 && under[0] < 0.7, "{under:?}");
    assert!(
        changed(&irons, &free, cx - 10, cy + 1, cx + 10, cy + 40) > 500,
        "the sight stands under the middle of the view"
    );
    assert!(
        close(pixel(&irons, 440, 306), pixel(&free, 440, 306), 0.02),
        "the weapon left the hip"
    );
}

#[test]
fn switching_lowers_the_weapon_in_the_hands() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }

    let free = show(&mut r, Carry::Bare, true, None, eyes(false));
    let rest = show(&mut r, Carry::Slots(0), true, Some(Held::HIP), eyes(false));
    let (world, _) = world(Carry::Slots(0));
    let id = world.entities().next().unwrap().id;
    r.set_hands(BTreeMap::from([(
        id,
        Hands {
            active: 1,
            switching: Some(Switch {
                from: 0,
                to: 1,
                progress: 0.25,
            }),
        },
    )]));
    let lowered = shoot(&mut r, eyes(false));
    save("render-slots-switch-lowered.png", &lowered);
    let rest_y = centroid_y(&rest, &free, WIDTH / 2, HEIGHT / 2, WIDTH, HEIGHT).unwrap();
    let lower_y = centroid_y(&lowered, &free, WIDTH / 2, HEIGHT / 2, WIDTH, HEIGHT).unwrap();
    println!("switch centroid: rest {rest_y}, lowered {lower_y}");
    assert!(lower_y > rest_y, "rest {rest_y}, lowered {lower_y}");
}

#[test]
fn each_slot_uses_its_own_sight_and_muzzle() {
    let (scene, _) = world(Carry::Slots(0));
    let entity = scene.entities().next().unwrap();
    let rifle = gamecraft_render::held::carried_in(&scene, entity, Some(0)).unwrap();
    let sidearm = gamecraft_render::held::carried_in(&scene, entity, Some(1)).unwrap();
    assert!(sidearm.sight_is_lens);
    assert_ne!(rifle.muzzle_m, sidearm.muzzle_m);
    assert!(rifle.muzzle_m.is_some());
    assert!(sidearm.muzzle_m.is_some());
    let (bare, _) = world(Carry::Bare);
    assert!(gamecraft_render::held::carried(&bare, bare.entities().next().unwrap()).is_none());
}

#[test]
fn repeated_slot_assets_only_put_the_held_instances_reticle_on_the_held_frame() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }
    let (mut world, hf) = world(Carry::Slots(1));
    let id = world.entities().next().unwrap().id;
    let weapons = world
        .entity_mut(id)
        .unwrap()
        .components
        .iter_mut()
        .find_map(|component| match component {
            Component::Weapons(weapons) => Some(weapons),
            _ => None,
        })
        .unwrap();
    weapons.slots[0].model = Some("models/sidearm.glb".into());
    let mut sockets = world.all_model_sockets().clone();
    let back = sockets
        .get_mut("models/soldier.glb")
        .unwrap()
        .get_mut("back")
        .unwrap();
    back.position = [0.0, 1.615, -0.15];
    back.rotation = [0.0, 0.0, 0.0, 1.0];
    world.set_model_sockets(sockets);
    r.set_followed_character(Some(id));
    r.set_hidden_character(Some(id));
    assert!(r.sync(&world, Some(&hf)).is_empty());
    r.set_held(Some(Held::settled(true)));
    let camera = eyes(true);
    let _ = shoot(&mut r, camera);
    let dots = r.reticle_dots(
        &camera,
        f64::from(WIDTH) / f64::from(HEIGHT),
        HEIGHT,
        0.1,
        0.0,
    );
    println!("repeated asset: {} visible held reticles", dots.len());
    assert_eq!(dots.len(), 1);
}

#[test]
fn each_held_slot_places_its_muzzle_flash_and_own_tracer() {
    use gamecraft_render::Shot;
    use gamecraft_render::effects::{Effects, OwnTracer, Tracer, TracerLook};
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }
    let mut muzzles = Vec::new();
    for slot in [0, 1] {
        let (world, hf) = world(Carry::Slots(slot));
        let id = world.entities().next().unwrap().id;
        let carried =
            gamecraft_render::held::carried_in(&world, world.entity(id).unwrap(), Some(slot))
                .unwrap();
        r.set_followed_character(Some(id));
        r.set_hidden_character(Some(id));
        assert!(r.sync(&world, Some(&hf)).is_empty());
        r.set_held(Some(Held::HIP));
        let rest = shoot(&mut r, eyes(false));
        let muzzle = r.held_muzzle().expect("the selected slot has a muzzle");
        let view = eyes(false);
        let eye = DVec3::from_array(view.position);
        let sight = gamecraft_world::held::Hold {
            sight_m: carried.sight_m,
            ..carried.hold
        };
        let frame = gamecraft_render::held::root_frame(
            eye,
            DVec3::from_array(view.target) - eye,
            Held::HIP,
            &sight,
        )
        .unwrap();
        let expected = frame.transform_point3(DVec3::from_array(carried.muzzle_m.unwrap()));
        assert!((DVec3::from_array(muzzle) - expected).length() < 1e-6);
        muzzles.push(muzzle);
        r.set_effects(&Effects {
            own_tracers: vec![OwnTracer {
                launch: [0.0, 1.65, 0.0],
                tracer: Tracer {
                    from: [0.0, 1.65, 0.0],
                    to: [0.0, 1.65, -2.0],
                    age_s: 0.0,
                    look: TracerLook::DEFAULT,
                },
            }],
            ..Default::default()
        });
        let tracer = shoot(&mut r, eyes(false));
        let tracer_pixels = changed(&rest, &tracer, 0, 0, WIDTH, HEIGHT);
        assert!(
            tracer_pixels > 2,
            "slot {slot}: tracer changed {tracer_pixels} pixels"
        );
        r.shot(id, Shot::Fire, 0.0, [0.0, 1.65, 0.0], None);
        let flash = shoot(&mut r, eyes(false));
        let flash_pixels = changed(&tracer, &flash, 0, 0, WIDTH, HEIGHT);
        println!("slot {slot}: tracer {tracer_pixels} pixels, shot {flash_pixels} pixels");
        assert!(
            flash_pixels > 2,
            "slot {slot}: shot changed {flash_pixels} pixels"
        );
        assert!(r.held_muzzle().is_some(), "slot {slot} has a flash muzzle");
        r.set_effects(&Effects::default());
        r.playback_mut_for_test().clear();
    }
    assert_ne!(
        muzzles[0], muzzles[1],
        "the slots have different drawn muzzles"
    );
}

#[test]
fn switch_clips_override_held_state_only_while_they_animate_the_part() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }

    let (world, hf) = world(Carry::Slots(1));
    let id = world.entities().next().unwrap().id;
    r.set_followed_character(Some(id));
    r.set_hidden_character(Some(id));
    assert!(r.sync(&world, Some(&hf)).is_empty());
    r.set_held(Some(Held::HIP));
    let set_state = |r: &mut WorldRenderer, enabled| {
        r.set_held_parts(if enabled {
            BTreeMap::from([(
                id,
                vec![HeldPart {
                    node: "slide".into(),
                    clip: Some("slide_open".into()),
                }],
            )])
        } else {
            BTreeMap::new()
        });
    };
    set_state(&mut r, false);
    let rest = shoot(&mut r, eyes(false));
    set_state(&mut r, true);
    let held = shoot(&mut r, eyes(false));
    assert!(changed(&rest, &held, 0, 0, WIDTH, HEIGHT) > 20);
    for (from, to, progress) in [(1, 0, 0.25), (0, 1, 0.75)] {
        r.set_hands(BTreeMap::from([(
            id,
            Hands {
                active: to,
                switching: Some(Switch { from, to, progress }),
            },
        )]));
        set_state(&mut r, false);
        let animated = shoot(&mut r, eyes(false));
        set_state(&mut r, true);
        let animated_with_state = shoot(&mut r, eyes(false));
        assert_eq!(
            changed(&animated, &animated_with_state, 0, 0, WIDTH, HEIGHT),
            0,
            "switch clip should take precedence at {progress}"
        );
    }
}

#[test]
fn switch_animation_of_a_part_parent_keeps_the_held_part_state() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }
    let (world, hf) = world(Carry::Slots(1));
    let id = world.entities().next().unwrap().id;
    r.set_followed_character(Some(id));
    r.set_hidden_character(Some(id));
    r.set_hands(BTreeMap::from([(
        id,
        Hands {
            active: 0,
            switching: Some(Switch {
                from: 1,
                to: 0,
                progress: 0.25,
            }),
        },
    )]));
    r.set_held(Some(Held::HIP));
    r.set_held_parts(BTreeMap::from([(
        id,
        vec![HeldPart {
            node: "slide".into(),
            clip: Some("slide_open".into()),
        }],
    )]));
    r.provide_asset("models/sidearm.glb", parented_sidearm(false));
    assert!(r.sync(&world, Some(&hf)).is_empty());
    let held = shoot(&mut r, eyes(false));
    r.provide_asset("models/sidearm.glb", parented_sidearm(true));
    assert!(r.sync(&world, Some(&hf)).is_empty());
    let combined = shoot(&mut r, eyes(false));
    let difference = changed(&held, &combined, 0, 0, WIDTH, HEIGHT);
    println!("parent switch with held state: {difference} changed pixels");
    assert!(
        difference > 20,
        "the held part must follow its animated parent"
    );
    r.set_held_parts(BTreeMap::new());
    let animated = shoot(&mut r, eyes(false));
    assert!(
        changed(&animated, &combined, 0, 0, WIDTH, HEIGHT) > 20,
        "the held state must also move the part"
    );
}
