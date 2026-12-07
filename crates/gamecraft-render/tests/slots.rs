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
//! (`tests/held.rs`'s numbers). A slot without a `model`, on a model that mounts nothing at
//! its held socket, draws nothing. A slot's `model` is drawn with its `attachments` (a
//! launcher and a rifle with a red dot on its rail), first and third person, on the frame and
//! at the muzzle of the same weapons mounted on a plain `launcher` character; a slot without a
//! `model` holds what the character's model mounts at its held socket (`hand_r` when it names
//! none); and over a switch the hold is that of the slot in the hands, lowered. Those stills are
//! `out/slots-evidence/` at 1280x720, the others `out/render-slots-*.png`. The GPU tests skip
//! without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`). The models are built in the
//! test.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_math::{DMat4, DVec3, deg_to_rad};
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
/// front of its chest, to the right, where a sidearm is held pointing ahead; `hand_r`, the
/// hand a held item is mounted on, at the same place.
fn soldier() -> Vec<u8> {
    glb(&[
        Part::cube("body", [0.0, 0.0, 0.0], [0.5, 1.8, 0.3], BODY),
        Part::empty("socket_rifle", [0.0, 1.5, -0.1]),
        Part::empty("socket_back", [-0.08, 1.55, 0.19]).turned(UP),
        Part::empty("socket_hip", [0.30, 0.95, 0.02]).turned(DOWN),
        Part::empty("socket_hands", [0.12, 1.25, -0.3]),
        Part::empty("socket_hand_r", [0.12, 1.25, -0.3]),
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
        Part::empty("socket_rail_top", [0.0, 0.052, -0.05]),
    ])
}

/// A rocket launcher: a tube 1.1 m long on its bore, a warhead at the front, a wooden grip
/// under the middle, a sight point 6 cm over the bore behind the grip, and the hold its tube
/// declares: at the hip it sits 10 cm right, 25 cm under and 15 cm ahead of the eye.
fn launcher() -> Vec<u8> {
    glb(&[
        Part::cube("tube", [0.0, 0.0, 0.0], [0.04, 0.04, 1.1], GUN).extras(json!({
            "gamecraft": {"hold": {"hip_m": [0.1, -0.25, -0.15], "hip_deg": [0.0, 2.0, 4.0],
                                    "sight": "sight_point"}}
        })),
        Part::cube("warhead", [0.0, 0.0, -0.66], [0.08, 0.08, 0.22], SIDEARM),
        Part::cube(
            "grip",
            [0.0, -0.09, 0.1],
            [0.03, 0.14, 0.04],
            [0.4, 0.25, 0.1],
        ),
        Part::empty("sight_point", [0.0, 0.06, 0.2]),
        Part::empty("socket_muzzle", [0.0, 0.0, -0.55]),
    ])
}

/// A red dot sight: a housing 3 cm wide and 4 cm tall whose origin meets the rail, a red
/// window 2 cm square on the sight line 4.5 cm over the rail declaring the reticle (its node
/// is the lens).
fn reddot() -> Vec<u8> {
    glb(&[
        Part::cube("housing", [0.015, 0.0, 0.0], [0.006, 0.04, 0.05], GUN),
        Part::cube("housing_l", [-0.015, 0.0, 0.0], [0.006, 0.04, 0.05], GUN),
        Part::empty("lens", [0.0, 0.045, 0.0]).extras(json!({
            "gamecraft": {"reticle": {"shape": "dot", "radius_moa": 2, "aperture_m": 0.012}}
        })),
        Part::cube("window", [0.0, 0.045, 0.0], [0.024, 0.024, 0.002], LENS),
    ])
}

/// The red dot as a telescopic sight (`docs/design/held-weapon.md`, *Magnification*): the
/// same housing, its lens a 4x telescope with the image of a reticle and an eyepiece 40 mm
/// across. Aimed through it, the optic's own model is left out of the first person and the
/// eyepiece is drawn over the picture; the two optics differ only in what their lens declares.
fn scope() -> Vec<u8> {
    glb(&[
        Part::cube("housing", [0.015, 0.0, 0.0], [0.006, 0.04, 0.05], GUN),
        Part::cube("housing_l", [-0.015, 0.0, 0.0], [0.006, 0.04, 0.05], GUN),
        Part::empty("lens", [0.0, 0.045, 0.0]).extras(json!({
            "gamecraft": {"reticle": {"shape": "dot", "radius_moa": 2, "aperture_m": 0.012,
                                      "magnification": 4, "reticle_image": RETICLE_IMAGE,
                                      "eyepiece_diameter_m": 0.04}}
        })),
        Part::cube("window", [0.0, 0.045, 0.0], [0.024, 0.024, 0.002], LENS),
    ])
}

/// The path of the scope's reticle image, as its lens names it (inside `assets/`).
const RETICLE_IMAGE: &str = "ui/reticles/crosshair.png";

/// The reticle image: 64 x 64 pixels, a black cross two pixels wide whose crossing is the
/// image's centre, a gap of 16 pixels around it, transparent elsewhere, and a green marker of
/// the four middle pixels: where the marker lands is where the sight line is (a PNG with
/// alpha).
fn reticle_image() -> Vec<u8> {
    let mut rgba = vec![0u8; 64 * 64 * 4];
    let mut paint = |x: usize, y: usize, rgb: [u8; 3]| {
        let i = (y * 64 + x) * 4;
        rgba[i..i + 3].copy_from_slice(&rgb);
        rgba[i + 3] = 255;
    };
    for k in 0..64 {
        if (24..40).contains(&k) {
            continue;
        }
        for arm in [31, 32] {
            paint(k, arm, [0, 0, 0]);
            paint(arm, k, [0, 0, 0]);
        }
    }
    for x in [31, 32] {
        for y in [31, 32] {
            paint(x, y, [0, 255, 0]);
        }
    }
    encode_png(&rgba, 64, 64).unwrap()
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
const FILES: [ModelFile; 6] = [
    ("models/soldier.glb", soldier),
    ("models/rifle.glb", rifle),
    ("models/sidearm.glb", sidearm),
    ("models/launcher.glb", launcher),
    ("models/reddot.glb", reddot),
    ("models/scope.glb", scope),
];
const SOLDIER_GLB: &str = "models/soldier.glb";
const RIFLE_GLB: &str = "models/rifle.glb";
const SIDEARM_GLB: &str = "models/sidearm.glb";
const LAUNCHER_GLB: &str = "models/launcher.glb";
const REDDOT_GLB: &str = "models/reddot.glb";
const SCOPE_GLB: &str = "models/scope.glb";

/// What the host measures in the models: their sockets, and what they declare for the first
/// person: the weapons a hold, the optic its lens; the body nothing.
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
        if path == SOLDIER_GLB {
            assert!(
                summary.held.is_empty(),
                "{path} declares no hold and has no lens"
            );
        } else {
            if path == REDDOT_GLB || path == SCOPE_GLB {
                assert!(
                    summary.held.hold.is_none() && summary.held.lens_m.is_some(),
                    "{path} declares no hold but has a lens"
                );
            } else {
                assert!(summary.held.hold.is_some(), "{path} declares no hold");
            }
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
    /// A launcher and a rifle with a red dot on its rail, each a slot's model (the rifle's
    /// red dot through the slot's `attachments`), the slot `active` in its hands: the
    /// launcher is held at the chest and stowed on the back, the rifle held at the chest and
    /// stowed on the hip.
    Loadout(usize),
    /// A plain `launcher` character with the same two weapons mounted on its model: the one
    /// `active` at the chest, the other where the loadout stows it; the rifle carries the red
    /// dot on its rail.
    LoadoutMounted(usize),
    /// A launcher that is a slot's model, and a sidearm slot without a model (no `held_socket`
    /// either): the sidearm is what the soldier's model mounts at `hand_r`.
    Fallback(usize),
    /// A plain `launcher` character with the sidearm on its `hand_r` and the launcher mounted
    /// on its back.
    FallbackMounted,
}

/// The rifle mounted on `socket`, with the red dot on its rail.
fn rifle_with_reddot(socket: &str) -> Attachment {
    Attachment {
        attachments: vec![Attachment::new("rail_top", REDDOT_GLB)],
        ..Attachment::new(socket, RIFLE_GLB)
    }
}

/// The world of `carry`: a soldier at the origin facing -Z, its `model` and its `weapons`.
fn carrying(
    model: Model,
    weapons: Option<Weapons>,
    launcher: Option<Launcher>,
) -> (World, gamecraft_world::HeightField) {
    let (mut world, hf) = flat();
    let (sockets, held) = measure();
    world.set_model_sockets(sockets);
    world.set_model_holds(held);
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

/// A world with one soldier at the origin facing -Z carrying `carry`, and the ground.
fn world(carry: Carry) -> (World, gamecraft_world::HeightField) {
    let slot = |name: &str, model: Option<&str>, at: &str, stowed: &str| WeaponSlot {
        name: name.to_owned(),
        launcher: Launcher::default(),
        model: model.map(str::to_owned),
        held_socket: Some(at.to_owned()),
        stowed_socket: Some(stowed.to_owned()),
        attachments: Vec::new(),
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
                attachments: vec![Attachment::new("rifle", RIFLE_GLB)],
                ..Model::of(SOLDIER_GLB)
            },
            None,
            Some(Launcher::default()),
        ),
        Carry::Loadout(active) => {
            let launcher_slot = WeaponSlot {
                attachments: Vec::new(),
                ..slot("launcher", Some(LAUNCHER_GLB), "rifle", "back")
            };
            let rifle_slot = WeaponSlot {
                attachments: rifle_with_reddot("rifle").attachments,
                ..slot("rifle", Some(RIFLE_GLB), "rifle", "hip")
            };
            return carrying(
                Model::of(SOLDIER_GLB),
                Some(Weapons {
                    slots: vec![launcher_slot, rifle_slot],
                    active,
                }),
                None,
            );
        }
        Carry::LoadoutMounted(active) => {
            // The one in the hands at the chest, the other where the loadout stows it.
            let (held, stowed) = match active {
                0 => (
                    Attachment::new("rifle", LAUNCHER_GLB),
                    rifle_with_reddot("hip"),
                ),
                _ => (
                    rifle_with_reddot("rifle"),
                    Attachment::new("back", LAUNCHER_GLB),
                ),
            };
            return carrying(
                Model {
                    attachments: vec![held, stowed],
                    ..Model::of(SOLDIER_GLB)
                },
                None,
                Some(Launcher::default()),
            );
        }
        Carry::Fallback(active) => {
            let launcher_slot = WeaponSlot {
                attachments: Vec::new(),
                ..slot("launcher", Some(LAUNCHER_GLB), "rifle", "back")
            };
            let sidearm_slot = WeaponSlot {
                held_socket: None,
                stowed_socket: None,
                ..slot("sidearm", None, "", "")
            };
            // The soldier's own model mounts the sidearm on its hand: what the slot
            // without a model holds.
            return carrying(
                Model {
                    attachments: vec![Attachment::new("hand_r", SIDEARM_GLB)],
                    ..Model::of(SOLDIER_GLB)
                },
                Some(Weapons {
                    slots: vec![launcher_slot, sidearm_slot],
                    active,
                }),
                None,
            );
        }
        Carry::FallbackMounted => {
            return carrying(
                Model {
                    // The held item first: a plain character holds the first model mounted
                    // on its own model.
                    attachments: vec![
                        Attachment::new("hand_r", SIDEARM_GLB),
                        Attachment::new("back", LAUNCHER_GLB),
                    ],
                    ..Model::of(SOLDIER_GLB)
                },
                None,
                Some(Launcher::default()),
            );
        }
    };
    carrying(model, weapons, launcher)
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

/// A picture of WIDTH_EVIDENCE x HEIGHT_EVIDENCE.
fn still(r: &mut WorldRenderer, camera: Camera) -> Picture {
    r.render(&PictureRequest {
        width: WIDTH_EVIDENCE,
        height: HEIGHT_EVIDENCE,
        camera,
        time_s: 0.0,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

const WIDTH_EVIDENCE: u32 = 1280;
const HEIGHT_EVIDENCE: u32 = 720;

/// Writes an evidence still to `out/slots-evidence/`.
fn evidence(name: &str, p: &Picture) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR")
        .map_or_else(
            || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out"),
            std::path::PathBuf::from,
        )
        .join("slots-evidence");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

/// The first-person picture, the held frame and the muzzle of the soldier of `world` through
/// its own eyes, with `held` in its hands and `hands` saying its slots.
fn through_eyes(
    r: &mut WorldRenderer,
    world: &World,
    hf: &gamecraft_world::HeightField,
    held: Option<Held>,
    hands: Hands,
    camera: Camera,
) -> (Picture, Option<DMat4>, Option<[f64; 3]>) {
    let id = world.entities().next().unwrap().id;
    r.set_followed_character(Some(id));
    r.set_hidden_character(Some(id));
    r.set_hands(BTreeMap::from([(id, hands)]));
    let problems = r.sync(world, Some(hf));
    assert!(problems.is_empty(), "{problems:?}");
    r.set_held(held);
    let picture = shoot(r, camera);
    (picture, r.held_frame(), r.held_muzzle())
}

/// [`through_eyes`] without the picture: the body, its hands and what it holds are posed as
/// that picture poses them (`WorldRenderer::advance`), and the held frame and the muzzle are
/// read. Until 2026-12-07 a picture was drawn for these alone and thrown away.
fn posed_through_eyes(
    r: &mut WorldRenderer,
    world: &World,
    hf: &gamecraft_world::HeightField,
    held: Option<Held>,
    hands: Hands,
    camera: Camera,
) -> (Option<DMat4>, Option<[f64; 3]>) {
    let id = world.entities().next().unwrap().id;
    r.set_followed_character(Some(id));
    r.set_hidden_character(Some(id));
    r.set_hands(BTreeMap::from([(id, hands)]));
    let problems = r.sync(world, Some(hf));
    assert!(problems.is_empty(), "{problems:?}");
    r.set_held(held);
    r.advance(camera, 0.0).unwrap();
    (r.held_frame(), r.held_muzzle())
}

/// A picture of the soldier of `world` from `camera`, nobody's eyes, with `hands` saying its
/// slots.
fn from_outside(
    r: &mut WorldRenderer,
    world: &World,
    hf: &gamecraft_world::HeightField,
    hands: Hands,
    camera: Camera,
) -> Picture {
    let id = world.entities().next().unwrap().id;
    r.set_followed_character(Some(id));
    r.set_hidden_character(None);
    r.set_hands(BTreeMap::from([(id, hands)]));
    let problems = r.sync(world, Some(hf));
    assert!(problems.is_empty(), "{problems:?}");
    r.set_held(None);
    shoot(r, camera)
}

/// [`from_outside`] as a 1280x720 still.
fn outside_still(
    r: &mut WorldRenderer,
    world: &World,
    hf: &gamecraft_world::HeightField,
    hands: Hands,
    camera: Camera,
) -> Picture {
    let id = world.entities().next().unwrap().id;
    r.set_followed_character(Some(id));
    r.set_hidden_character(None);
    r.set_hands(BTreeMap::from([(id, hands)]));
    let problems = r.sync(world, Some(hf));
    assert!(problems.is_empty(), "{problems:?}");
    r.set_held(None);
    still(r, camera)
}

/// What `carried` says of the weapon: its hold, its sight, its muzzle, and whether the sight
/// is the lens of a red dot.
fn carried_parts(
    carried: &gamecraft_render::held::Carried,
) -> (
    gamecraft_world::held::Hold,
    [f64; 3],
    Option<[f64; 3]>,
    bool,
) {
    (
        carried.hold,
        carried.sight_m,
        carried.muzzle_m,
        carried.sight_is_lens,
    )
}

/// The largest distance between two frames or two points; 0 when both are `None`, infinite
/// when one is.
fn frames_apart(a: Option<DMat4>, b: Option<DMat4>) -> f64 {
    match (a, b) {
        (Some(a), Some(b)) => a
            .to_cols_array()
            .iter()
            .zip(b.to_cols_array())
            .map(|(x, y)| (x - y).abs())
            .fold(0.0, f64::max),
        (None, None) => 0.0,
        _ => f64::INFINITY,
    }
}

fn points_apart(a: Option<[f64; 3]>, b: Option<[f64; 3]>) -> f64 {
    match (a, b) {
        (Some(a), Some(b)) => DVec3::from_array(a).distance(DVec3::from_array(b)),
        (None, None) => 0.0,
        _ => f64::INFINITY,
    }
}

/// The same numbers through the same code, so nothing but rounding.
const SAME_M: f64 = 1e-9;

/// The slot's model is drawn with what is mounted on it, as the same weapon mounted on a plain
/// `launcher` character is: the hold, the sight through the red dot's lens, the muzzle, the
/// held frame and the first-person picture, number for number and pixel for pixel, for the
/// launcher and for the rifle; from outside the red dot is on the rifle at the chest.
#[test]
fn a_slots_model_is_drawn_with_its_attachments_as_the_mounted_weapon_is() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }
    for (slot, weapon) in [(0, LAUNCHER_GLB), (1, RIFLE_GLB)] {
        let (loadout, hf) = world(Carry::Loadout(slot));
        let entity = loadout.entities().next().unwrap();
        let carried = gamecraft_render::held::carried_in(&loadout, entity, Some(slot)).unwrap();
        let (plain, _) = world(Carry::LoadoutMounted(slot));
        let mounted = gamecraft_render::held::carried(&plain, plain.entities().next().unwrap());
        assert!(
            matches!(carried.weapon, gamecraft_render::held::Mount::Slot(i, _) if i == slot),
            "{:?}",
            carried.weapon
        );
        assert_eq!(
            carried_parts(&carried),
            carried_parts(&mounted.unwrap()),
            "{weapon}"
        );
        assert_eq!(
            carried.sight_is_lens,
            slot == 1,
            "the red dot is the sight of the rifle alone"
        );
        // First person: at the hip, and aimed through the red dot.
        for aiming in [false, true] {
            let (mine, my_frame, my_muzzle) = through_eyes(
                &mut r,
                &loadout,
                &hf,
                Some(Held::settled(aiming)),
                Hands::on_document(slot),
                eyes(aiming),
            );
            let (theirs, their_frame, their_muzzle) = through_eyes(
                &mut r,
                &plain,
                &hf,
                Some(Held::settled(aiming)),
                Hands::on_document(slot),
                eyes(aiming),
            );
            assert!(
                frames_apart(my_frame, their_frame) <= SAME_M,
                "{weapon} aiming {aiming}: {my_frame:?} against {their_frame:?}"
            );
            assert!(points_apart(my_muzzle, their_muzzle) <= SAME_M, "{weapon}");
            let differing = changed(&mine, &theirs, 0, 0, WIDTH, HEIGHT);
            assert_eq!(
                differing, 0,
                "{weapon} aiming {aiming}: the pictures differ"
            );
            if aiming {
                let dots = r.reticle_dots(
                    &eyes(true),
                    f64::from(WIDTH) / f64::from(HEIGHT),
                    HEIGHT,
                    0.1,
                    0.0,
                );
                // One dot, however many scenes were built before: the rows that declare
                // reticles are not counted twice over the rebuilds.
                assert_eq!(dots.len(), usize::from(slot == 1), "{weapon}");
                if slot == 1 {
                    // The red dot is in the middle of the view when it is aimed.
                    let (x, y) = projected(&eyes(true), dots[0].point);
                    assert!(
                        (x - f64::from(WIDTH) / 2.0).abs() < 2.0
                            && (y - f64::from(HEIGHT) / 2.0).abs() < 2.0,
                        "the dot is at ({x}, {y})"
                    );
                }
            }
        }
        // From outside: the weapon in the hands at the chest, the other stowed, the red dot
        // on the rifle; the picture is the mounted character's.
        let mine = from_outside(&mut r, &loadout, &hf, Hands::on_document(slot), side());
        let theirs = from_outside(&mut r, &plain, &hf, Hands::on_document(slot), side());
        let differing = changed(&mine, &theirs, 0, 0, WIDTH, HEIGHT);
        println!("{weapon} from outside: {differing} differing pixels");
        if differing > 0 {
            println!(
                "differing pixels' bounding box: {:?}",
                bounding_box(&mine, &theirs)
            );
            save(&format!("render-slots-loadout-{weapon}-outside.png"), &mine);
            save(
                &format!("render-slots-mounted-{weapon}-outside.png"),
                &theirs,
            );
        }
        assert_eq!(differing, 0, "{weapon} from outside: the pictures differ");
        if slot == 1 {
            // The red dot on the rifle at the chest: the picture differs from the same
            // soldier whose slot mounts nothing, around the chest.
            let (mut bare, hf_bare) = world(Carry::Loadout(1));
            if let Some(Component::Weapons(w)) = bare
                .entity_mut(entity.id)
                .unwrap()
                .components
                .iter_mut()
                .find(|c| matches!(c, Component::Weapons(_)))
            {
                w.slots[1].attachments.clear();
            }
            // At the evidence size, where the optic covers enough pixels to count.
            r.resize(WIDTH_EVIDENCE, HEIGHT_EVIDENCE);
            let view = side();
            let with = outside_still(&mut r, &loadout, &hf, Hands::on_document(1), view);
            evidence("third-person-rifle-with-red-dot.png", &with);
            let without = outside_still(&mut r, &bare, &hf_bare, Hands::on_document(1), view);
            // The optic on the rifle's rail at the chest (`projected` speaks 640x360).
            let (x, y) = projected(&view, [CHEST[0], CHEST[1] + 0.1, CHEST[2] - 0.15]);
            let (x, y) = (
                x * f64::from(WIDTH_EVIDENCE) / f64::from(WIDTH),
                y * f64::from(HEIGHT_EVIDENCE) / f64::from(HEIGHT),
            );
            let (x0, y0, x1, y1) = (
                (x - 40.0).max(0.0) as u32,
                (y - 40.0).max(0.0) as u32,
                (x + 40.0).min(f64::from(WIDTH_EVIDENCE)) as u32,
                (y + 40.0).min(f64::from(HEIGHT_EVIDENCE)) as u32,
            );
            let differing = changed(&with, &without, x0, y0, x1, y1);
            println!("red dot on the rifle: {differing} differing pixels round its place");
            assert!(differing > 10, "the red dot shows at the chest");
            assert_eq!(
                changed(&with, &without, 0, 0, WIDTH_EVIDENCE, HEIGHT_EVIDENCE) - differing,
                0,
                "nothing else differs"
            );
            r.resize(WIDTH, HEIGHT);
        }
    }
    // Evidence stills at 1280x720: each weapon in the hands, first and third person.
    r.resize(WIDTH_EVIDENCE, HEIGHT_EVIDENCE);
    for slot in [0, 1] {
        let (loadout, hf) = world(Carry::Loadout(slot));
        let id = loadout.entities().next().unwrap().id;
        r.set_followed_character(Some(id));
        r.set_hidden_character(Some(id));
        r.set_hands(BTreeMap::from([(id, Hands::on_document(slot))]));
        assert!(r.sync(&loadout, Some(&hf)).is_empty());
        let name = if slot == 0 { "launcher" } else { "rifle" };
        r.set_held(Some(Held::HIP));
        evidence(
            &format!("first-person-{name}-hip.png"),
            &still(&mut r, eyes(false)),
        );
        r.set_held(Some(Held::settled(true)));
        evidence(
            &format!("first-person-{name}-aimed.png"),
            &still(&mut r, eyes(true)),
        );
        r.set_hidden_character(None);
        r.set_held(None);
        // A character is listed again, body and all, by the sync after it is unhidden.
        assert!(r.sync(&loadout, Some(&hf)).is_empty());
        evidence(&format!("third-person-{name}.png"), &still(&mut r, side()));
    }
}

/// A slot without a `model` holds what the character's model mounts at its held socket: the
/// sidearm on `hand_r` (the slot names no `held_socket`), on the held frame, with its red dot
/// as the sight, as the same sidearm mounted on a plain `launcher` character's hand is; the
/// launcher beside it is a slot's model as before. A slot without a model on a model that
/// mounts nothing there still holds nothing.
#[test]
fn a_slot_without_a_model_holds_what_the_model_mounts_at_the_hand() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }
    let (loadout, hf) = world(Carry::Fallback(1));
    let entity = loadout.entities().next().unwrap();
    let carried = gamecraft_render::held::carried_in(&loadout, entity, Some(1)).unwrap();
    let (plain, _) = world(Carry::FallbackMounted);
    let mounted = gamecraft_render::held::carried(&plain, plain.entities().next().unwrap());
    assert!(
        matches!(
            carried.weapon,
            gamecraft_render::held::Mount::Attached(ref path) if path == &["hand_r".to_string()]
        ),
        "{:?}",
        carried.weapon
    );
    assert_eq!(carried_parts(&carried), carried_parts(&mounted.unwrap()));
    assert!(carried.sight_is_lens, "the sidearm's red dot is the sight");
    for aiming in [false, true] {
        let (mine, my_frame, my_muzzle) = through_eyes(
            &mut r,
            &loadout,
            &hf,
            Some(Held::settled(aiming)),
            Hands::on_document(1),
            eyes(aiming),
        );
        let (theirs, their_frame, their_muzzle) = through_eyes(
            &mut r,
            &plain,
            &hf,
            Some(Held::settled(aiming)),
            Hands::on_document(1),
            eyes(aiming),
        );
        assert!(my_frame.is_some(), "the sidearm is held");
        assert!(
            frames_apart(my_frame, their_frame) <= SAME_M,
            "{my_frame:?}"
        );
        assert!(points_apart(my_muzzle, their_muzzle) <= SAME_M);
        assert_eq!(changed(&mine, &theirs, 0, 0, WIDTH, HEIGHT), 0);
    }
    let mine = from_outside(&mut r, &loadout, &hf, Hands::on_document(1), side());
    let theirs = from_outside(&mut r, &plain, &hf, Hands::on_document(1), side());
    assert_eq!(changed(&mine, &theirs, 0, 0, WIDTH, HEIGHT), 0);
    // The other slot's model is held as a slot's model is.
    let (loadout, hf) = world(Carry::Fallback(0));
    let carried =
        gamecraft_render::held::carried_in(&loadout, loadout.entities().next().unwrap(), Some(0))
            .unwrap();
    assert!(matches!(
        carried.weapon,
        gamecraft_render::held::Mount::Slot(0, _)
    ));
    let (mine, my_frame, my_muzzle) = through_eyes(
        &mut r,
        &loadout,
        &hf,
        Some(Held::HIP),
        Hands::on_document(0),
        eyes(false),
    );
    let (launcher, hf_launcher) = world(Carry::Loadout(0));
    let (theirs, their_frame, their_muzzle) = through_eyes(
        &mut r,
        &launcher,
        &hf_launcher,
        Some(Held::HIP),
        Hands::on_document(0),
        eyes(false),
    );
    assert!(frames_apart(my_frame, their_frame) <= SAME_M);
    assert!(points_apart(my_muzzle, their_muzzle) <= SAME_M);
    assert_eq!(changed(&mine, &theirs, 0, 0, WIDTH, HEIGHT), 0);
    // Nothing mounted at the held socket: nothing is held.
    let (bare, hf_bare) = world(Carry::Bare);
    let (frame, muzzle) = posed_through_eyes(
        &mut r,
        &bare,
        &hf_bare,
        Some(Held::HIP),
        Hands::on_document(1),
        eyes(false),
    );
    assert!(frame.is_none() && muzzle.is_none());
    // Evidence: the sidearm in the hands.
    let (loadout, hf) = world(Carry::Fallback(1));
    let id = loadout.entities().next().unwrap().id;
    r.resize(WIDTH_EVIDENCE, HEIGHT_EVIDENCE);
    r.set_followed_character(Some(id));
    r.set_hidden_character(Some(id));
    r.set_hands(BTreeMap::from([(id, Hands::on_document(1))]));
    assert!(r.sync(&loadout, Some(&hf)).is_empty());
    r.set_held(Some(Held::HIP));
    evidence(
        "first-person-fallback-sidearm.png",
        &still(&mut r, eyes(false)),
    );
    r.set_hidden_character(None);
    r.set_held(None);
    assert!(r.sync(&loadout, Some(&hf)).is_empty());
    evidence("third-person-fallback-sidearm.png", &still(&mut r, side()));
}

/// Over a switch the hold is that of the slot in the hands: until the half the launcher's,
/// lowered, then the rifle's, lowered as far; each is the frame and muzzle the same weapon
/// has alone, lowered as far. From outside the weapon put away goes to its stowed socket and
/// the one drawn comes to the chest at the half.
#[test]
fn the_hold_follows_the_switch() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }
    let (loadout, hf) = world(Carry::Loadout(0));
    let alone = |r: &mut WorldRenderer, slot: usize, progress: f64| {
        // The weapon alone in the hands, lowered as far as the switch lowers it.
        let (loadout, hf) = world(Carry::Loadout(slot));
        posed_through_eyes(
            r,
            &loadout,
            &hf,
            Some(Held::HIP),
            Hands {
                active: slot,
                switching: Some(Switch {
                    from: slot,
                    to: slot,
                    progress,
                }),
            },
            eyes(false),
        )
    };
    let (rifle_frame, _) = alone(&mut r, 1, 0.0);
    let (launcher_frame, _) = alone(&mut r, 0, 0.0);
    assert!(
        frames_apart(rifle_frame, launcher_frame) > 0.01,
        "the two weapons are held differently"
    );
    for (progress, held) in [(0.25, 0), (0.75, 1)] {
        let id = loadout.entities().next().unwrap().id;
        r.set_followed_character(Some(id));
        r.set_hidden_character(Some(id));
        r.set_hands(BTreeMap::from([(
            id,
            Hands {
                active: 1,
                switching: Some(Switch {
                    from: 0,
                    to: 1,
                    progress,
                }),
            },
        )]));
        assert!(r.sync(&loadout, Some(&hf)).is_empty());
        r.set_held(Some(Held::HIP));
        // The hold at this point of the switch is where the body poses for the weapon: no
        // picture is needed for that (one of 640 x 360 was drawn until 2026-12-07).
        r.advance(eyes(false), 0.0).unwrap();
        let (my_frame, my_muzzle) = (r.held_frame(), r.held_muzzle());
        let (their_frame, their_muzzle) = alone(&mut r, held, progress);
        assert!(
            frames_apart(my_frame, their_frame) <= SAME_M,
            "at {progress}: the hold is not slot {held}'s: {my_frame:?} against {their_frame:?}"
        );
        assert!(
            points_apart(my_muzzle, their_muzzle) <= SAME_M,
            "at {progress}"
        );
    }
    // From outside, at the quarter: the rifle still on the hip, the launcher at the chest;
    // at three quarters: the rifle at the chest, the launcher on the back.
    let view = side();
    let quarter = from_outside(
        &mut r,
        &loadout,
        &hf,
        Hands {
            active: 1,
            switching: Some(Switch {
                from: 0,
                to: 1,
                progress: 0.25,
            }),
        },
        view,
    );
    let three_quarters = from_outside(
        &mut r,
        &loadout,
        &hf,
        Hands {
            active: 1,
            switching: Some(Switch {
                from: 0,
                to: 1,
                progress: 0.75,
            }),
        },
        view,
    );
    let hip = region(&view, HIP, [HIP[0], HIP[1] - 0.5, HIP[2]], 12.0);
    let back = region(&view, BACK, [BACK[0], BACK[1] + 0.5, BACK[2]], 12.0);
    println!(
        "quarter: hip {}, back {}; three quarters: hip {}, back {}",
        changed(&quarter, &three_quarters, hip.0, hip.1, hip.2, hip.3),
        changed(&quarter, &three_quarters, back.0, back.1, back.2, back.3),
        changed(&three_quarters, &quarter, hip.0, hip.1, hip.2, hip.3),
        changed(&three_quarters, &quarter, back.0, back.1, back.2, back.3)
    );
    assert!(changed(&quarter, &three_quarters, hip.0, hip.1, hip.2, hip.3) > 20);
    assert!(changed(&quarter, &three_quarters, back.0, back.1, back.2, back.3) > 20);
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

/// The rectangle of the pixels that differ between two pictures, `(x0, y0, x1, y1)`; `None`
/// when none does.
fn bounding_box(a: &Picture, b: &Picture) -> Option<(u32, u32, u32, u32)> {
    let mut box_: Option<(u32, u32, u32, u32)> = None;
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            if !close(pixel(a, x, y), pixel(b, x, y), 0.05) {
                box_ = Some(match box_ {
                    None => (x, y, x + 1, y + 1),
                    Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1)),
                });
            }
        }
    }
    box_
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
    // The dots are where the pose puts them; the picture that posed the body until 2026-12-07
    // was thrown away.
    r.advance(camera, 0.0).unwrap();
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

/// The colour of the blue cube the scope looks at.
const TARGET: [f64; 3] = [0.05, 0.15, 0.95];

fn is_target(c: [f64; 3]) -> bool {
    c[2] > c[0] + 0.4 && c[2] > c[1] + 0.3
}

/// Whether a pixel is the grey of a weapon's model.
fn is_gun(c: [f64; 3]) -> bool {
    let lo = c.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = c.iter().copied().fold(0.0_f64, f64::max);
    hi - lo < 0.04 && (0.08..0.65).contains(&c[1])
}

fn is_black(c: [f64; 3]) -> bool {
    c.iter().all(|v| *v <= 0.02)
}

/// The rows of the target in the column `x`, from its top edge down to the row above `cy`
/// (where the sight line lies), plus one.
fn rows_above_the_sight_line(p: &Picture, x: u32, cy: u32, is: fn([f64; 3]) -> bool) -> u32 {
    let Some(last) = (0..cy).rev().find(|&y| is(pixel(p, x, y))) else {
        return 0;
    };
    let first = (0..=last)
        .rev()
        .take_while(|&y| is(pixel(p, x, y)))
        .last()
        .unwrap_or(0);
    last - first + 1
}

/// From the first to the last pixel of the row `y` that `is` says is the target, plus one.
fn row_span(p: &Picture, y: u32, is: fn([f64; 3]) -> bool) -> u32 {
    let columns: Vec<u32> = (0..p.width).filter(|&x| is(pixel(p, x, y))).collect();
    columns
        .last()
        .zip(columns.first())
        .map_or(0, |(l, f)| l - f + 1)
}

/// The pixels of `p` that are the green of the reticle's centre marker, and their centre.
fn green_centre(p: &Picture) -> Option<(f64, f64, u32)> {
    let is_green = |c: [f64; 3]| c[1] > c[0] + 0.3 && c[1] > c[2] + 0.3;
    let mut n = 0;
    let mut x = 0.0;
    let mut y = 0.0;
    for row in 0..p.height {
        for column in 0..p.width {
            if is_green(pixel(p, column, row)) {
                n += 1;
                x += f64::from(column);
                y += f64::from(row);
            }
        }
    }
    (n > 0).then_some((x / f64::from(n), y / f64::from(n), n))
}

/// The loadout of [`Carry::Loadout`] with `optic` on the rifle's rail, and a blue cube of 1 m
/// standing 10 m ahead of the soldier, its centre at the eye's height.
fn scoped(optic: &'static str) -> (World, gamecraft_world::HeightField) {
    let slot = |name: &str, model: &str, at: &str, stowed: &str, optic: Option<&str>| WeaponSlot {
        name: name.to_owned(),
        launcher: Launcher::default(),
        model: Some(model.to_owned()),
        held_socket: Some(at.to_owned()),
        stowed_socket: Some(stowed.to_owned()),
        attachments: optic
            .map(|optic| vec![Attachment::new("rail_top", optic)])
            .unwrap_or_default(),
        switch_s: WeaponSlot::DEFAULT_SWITCH_S,
    };
    let (mut world, hf) = carrying(
        Model::of(SOLDIER_GLB),
        Some(Weapons {
            slots: vec![
                slot("launcher", LAUNCHER_GLB, "rifle", "back", None),
                slot("rifle", RIFLE_GLB, "rifle", "hip", Some(optic)),
            ],
            active: 1,
        }),
        None,
    );
    world
        .add_entity(EntityDraft {
            name: "Target".into(),
            position: [0.0, 1.15, -10.0],
            components: vec![Component::Shape(gamecraft_world::Shape {
                visible: true,
                kind: gamecraft_world::ShapeKind::Box,
                size: [1.0; 3],
                color: TARGET.map(|v| v as f32),
                solid: false,
                ..gamecraft_world::Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf)
}

/// A view through the soldier's eyes level ahead, of `fov_y_deg`.
fn level(fov_y_deg: f64) -> Camera {
    Camera {
        position: [0.0, 1.65, 0.0],
        target: [0.0, 1.65, -10.0],
        fov_y_deg,
    }
}

/// A telescopic sight on a slot's model is looked through as it is on a character's own mounts
/// (`docs/design/held-weapon.md`, *Magnification*): the sight of the slot's rifle is the
/// scope's lens, the optic below the slot is the model left out of the first person while the
/// eye is at its eyepiece, and aimed through it the view is magnified 4x: a 1 m cube 10 m
/// ahead is four times the pixels of the plain aimed view, the corners are black outside the
/// eyepiece, the optic's housing is not drawn inside it, and the image of the reticle lies on
/// the sight line. At the hip the scope is drawn as the red dot is. The stills are
/// `out/slots-evidence/scope-on-slot-*.png`.
#[test]
fn a_scope_on_a_slot_s_rifle_is_looked_through_as_a_telescope() {
    use gamecraft_render::held::{Mount, carried_in, fov_lens_deg};
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }
    r.provide_asset(RETICLE_IMAGE, reticle_image());
    let (world, hf) = scoped(SCOPE_GLB);
    let walker = world.entities().next().unwrap();
    let carried = carried_in(&world, walker, Some(1)).expect("the slot's rifle is carried");
    let (_, held) = measure();
    let scope = held[SCOPE_GLB]
        .lens
        .clone()
        .expect("the scope's lens declares its telescope");
    assert_eq!(scope.magnification, 4.0);
    assert_eq!(scope.eyepiece_diameter_m, Some(0.04));
    // The sight is the scope's lens, the telescope is what the view magnifies by, and the
    // model left out while the eye is at the eyepiece is the optic below the slot; the rifle's
    // relief stays, the scope declaring none.
    assert!(carried.sight_is_lens);
    assert_eq!(carried.lens.as_ref(), Some(&scope));
    assert_eq!(
        carried.lens_model,
        Some(Mount::Slot(1, vec!["rail_top".into()]))
    );
    assert_eq!(carried.weapon, Mount::Slot(1, Vec::new()));
    assert_eq!(
        carried.hold.eye_relief_m,
        gamecraft_world::held::DEFAULT_EYE_RELIEF_M
    );
    let plain = gamecraft_world::held::Focus::default();
    let tangent = |deg: f64| deg_to_rad(deg / 2.0).tan();
    let (cx, cy) = (WIDTH / 2, HEIGHT / 2);
    // The plain aimed view at 1x with nothing in hand, and the view through the scope.
    let (one, _, _) = through_eyes(
        &mut r,
        &world,
        &hf,
        None,
        Hands::on_document(1),
        level(fov_deg(70.0, 1.0)),
    );
    let fov_4x = fov_lens_deg(70.0, 1.0, 0.0, plain, plain, Some(&scope));
    let (four, _, _) = through_eyes(
        &mut r,
        &world,
        &hf,
        Some(Held::settled(true)),
        Hands::on_document(1),
        level(fov_4x),
    );
    save("render-slots-scope-4x.png", &four);
    // A 1 m cube 10 m ahead, its face 9.5 m from the eye: its front face spans
    // tan(atan(0.5 / 9.5)) of the tangent of half the field, 32 pixels at 1x and 127 at 4x
    // over 360 lines. Its width is measured on a row beside the reticle's arms, and its height
    // from its top edge down to the sight line, doubled: at 4x the top of the rifle's
    // receiver, drawn as the naked eye sees it below the optic, covers the foot of the target
    // (the slot's rail sits on the receiver, lower than a mount of the character's own).
    let face = (0.5 / 9.5_f64).atan();
    let expected = |fov: f64| f64::from(HEIGHT) * face.tan() / tangent(fov);
    let (want_one, want_four) = (expected(fov_deg(70.0, 1.0)), expected(fov_4x));
    let (h_one, w_one) = (
        rows_above_the_sight_line(&one, cx, cy, is_target) * 2,
        row_span(&one, cy, is_target),
    );
    let (h_four, w_four) = (
        rows_above_the_sight_line(&four, cx + 20, cy, is_target) * 2,
        row_span(&four, cy - 20, is_target),
    );
    assert!(
        (f64::from(h_one) - want_one).abs() <= 2.5 && (f64::from(w_one) - want_one).abs() <= 2.5,
        "at 1x the target is {want_one} pixels, counted {h_one} by {w_one}"
    );
    assert!(
        (f64::from(h_four) - want_four).abs() <= 6.0
            && (f64::from(w_four) - want_four).abs() <= 6.0,
        "at 4x the target is {want_four} pixels, counted {h_four} by {w_four}"
    );
    let ratio = f64::from(h_four) / f64::from(h_one);
    assert!(
        (3.6..4.4).contains(&ratio),
        "the magnification is {ratio}, not 4"
    );
    // The eyepiece: 40 mm across from the rifle's relief (20 cm), 121 pixels of radius; black
    // outside it, the world inside until its edge.
    let relief = held[RIFLE_GLB].hold().eye_relief_m;
    let radius = f64::from(HEIGHT / 2) * (0.02 / relief).atan().tan() / tangent(fov_4x);
    assert!((radius - 121.0).abs() < 1.0, "{radius}");
    for (x, y) in [
        (2, 2),
        (WIDTH - 3, 2),
        (2, HEIGHT - 3),
        (WIDTH - 3, HEIGHT - 3),
    ] {
        assert!(
            is_black(pixel(&four, x, y)),
            "the corner {x}, {y} is black outside the eyepiece: {:?}",
            pixel(&four, x, y)
        );
    }
    let mut first_black = None;
    for d in 0..200 {
        let (x, y) = (cx - d, cy - d);
        if is_black(pixel(&four, x, y)) {
            first_black = Some(f64::from(d) * 2.0_f64.sqrt());
            break;
        }
    }
    let found = first_black.expect("the edge of the eyepiece is on the diagonal");
    assert!(
        (found - radius).abs() <= 6.0,
        "the eyepiece's edge is {radius} pixels from the middle, found at {found}"
    );
    // The optic's own model is not drawn: beside the target, at the lens's height, inside
    // the eyepiece there is the world, not the housing (its window would tint the target,
    // which shows untinted below; its ears would stand where the rifle's own top is).
    for (x, y, name) in [
        (cx - 90, cy + 5, "the left wall"),
        (cx + 90, cy + 5, "the right wall"),
    ] {
        let c = pixel(&four, x, y);
        assert!(
            !is_gun(c) && !is_black(c),
            "{name} is not drawn at {x}, {y}: {c:?}"
        );
    }
    // The image of the reticle, its height the lens's true field: 360 pixels, its arms two
    // pixels of 64, so 11 here, black over the target; a gap of 16 pixels of 64, so 90 here,
    // around the centre, where the target shows; beside the arms, the world.
    assert!(
        is_target(pixel(&four, cx + 30, cy - 30)),
        "inside the gap of the reticle, the target shows: {:?}",
        pixel(&four, cx + 30, cy - 30)
    );
    for (x, y, name) in [
        (cx + 60, cy, "the right arm over the target"),
        (cx - 60, cy, "the left arm over the target"),
        (cx, cy + 60, "the lower arm over the target"),
        (cx, cy - 60, "the upper arm over the target"),
    ] {
        assert!(
            is_black(pixel(&four, x, y)),
            "{name} is black at {x}, {y}: {:?}",
            pixel(&four, x, y)
        );
    }
    assert!(
        !is_black(pixel(&four, cx + 80, cy - 80)),
        "{:?}",
        pixel(&four, cx + 80, cy - 80)
    );
    // The centre of the reticle's image, its green marker, is on the sight line: the middle
    // of the view when the weapon is settled aimed, within a pixel.
    let (gx, gy, n) = green_centre(&four).expect("the reticle's marker is drawn");
    assert!(
        (gx - f64::from(cx)).abs() <= 1.5 && (gy - f64::from(cy)).abs() <= 1.5,
        "the reticle's centre is at ({gx}, {gy}), the sight line at ({cx}, {cy}); {n} pixels"
    );
    // At the hip the eye is not on the sight line: nothing is drawn over the picture, and the
    // scope's model is where the red dot's is (the two differ only in what their lens
    // declares).
    let (hip, _, _) = through_eyes(
        &mut r,
        &world,
        &hf,
        Some(Held::HIP),
        Hands::on_document(1),
        level(70.0),
    );
    save("render-slots-scope-hip.png", &hip);
    assert!(!is_black(pixel(&hip, 2, 2)) && !is_black(pixel(&hip, WIDTH - 3, HEIGHT - 3)));
    let (dotted, dot_hf) = scoped(REDDOT_GLB);
    let (dot_hip, _, _) = through_eyes(
        &mut r,
        &dotted,
        &dot_hf,
        Some(Held::HIP),
        Hands::on_document(1),
        level(70.0),
    );
    assert_eq!(
        changed(&hip, &dot_hip, 0, 0, WIDTH, HEIGHT),
        0,
        "the scope at the hip is drawn as the red dot is"
    );
    // The stills: looked through, and at the hip.
    let id = walker.id;
    r.set_followed_character(Some(id));
    r.set_hidden_character(Some(id));
    r.set_hands(BTreeMap::from([(id, Hands::on_document(1))]));
    assert!(r.sync(&world, Some(&hf)).is_empty());
    r.set_held(Some(Held::settled(true)));
    let aimed_still = still(&mut r, level(fov_4x));
    evidence("scope-on-slot-aimed.png", &aimed_still);
    r.set_held(Some(Held::HIP));
    let hip_still = still(&mut r, level(70.0));
    evidence("scope-on-slot-hip.png", &hip_still);
    // From outside, the scope is on the rifle at the chest, as the red dot is.
    let outside = outside_still(&mut r, &world, &hf, Hands::on_document(1), side());
    evidence("scope-on-slot-outside.png", &outside);
}

/// The pixels of `p` that are the red of the red dot's window (the lens colour, lit).
fn red_pixels(p: &Picture) -> usize {
    (0..p.height)
        .map(|y| {
            (0..p.width)
                .filter(move |&x| {
                    let c = pixel(p, x, y);
                    c[0] > c[1] + 0.25 && c[0] > c[2] + 0.25
                })
                .count()
        })
        .sum()
}

/// A slot's attachment is drawn by a renderer that has seen nothing else: its model is
/// uploaded with its slot's. It was drawn only once another world had made its asset
/// resident (a character's own mount of the same optic): in a fresh renderer the red dot on
/// the rifle's rail was nowhere, in the first person as from outside.
#[test]
fn a_slot_s_optic_is_drawn_by_a_fresh_renderer() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    r.resize(WIDTH, HEIGHT);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }
    let (loadout, hf) = world(Carry::Loadout(1));
    let id = loadout.entities().next().unwrap().id;
    // At the hip, through the soldier's eyes: the red dot's window stands on the rail.
    let (hip, _, _) = through_eyes(
        &mut r,
        &loadout,
        &hf,
        Some(Held::HIP),
        Hands::on_document(1),
        eyes(false),
    );
    let red = red_pixels(&hip);
    save("render-slots-fresh-hip.png", &hip);
    assert!(
        red > 50,
        "the red dot's window at the hip: {red} red pixels"
    );
    // From the side, the rifle with the red dot and the same rifle without it differ at the
    // chest, in a renderer that has drawn the first picture only.
    let (mut bare, hf_bare) = world(Carry::Loadout(1));
    if let Some(Component::Weapons(w)) = bare
        .entity_mut(id)
        .unwrap()
        .components
        .iter_mut()
        .find(|c| matches!(c, Component::Weapons(_)))
    {
        w.slots[1].attachments.clear();
    }
    r.resize(WIDTH_EVIDENCE, HEIGHT_EVIDENCE);
    let with = outside_still(&mut r, &loadout, &hf, Hands::on_document(1), side());
    let without = outside_still(&mut r, &bare, &hf_bare, Hands::on_document(1), side());
    let differing = changed(&with, &without, 0, 0, WIDTH_EVIDENCE, HEIGHT_EVIDENCE);
    assert!(
        differing > 10,
        "the red dot shows at the chest: {differing} pixels"
    );
}
