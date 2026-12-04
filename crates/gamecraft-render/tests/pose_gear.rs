//! A soldier holds his weapon and wears his gear, in the picture (`docs/design/characters.md`,
//! *The weapon pose* and *Gear on the wearer*): the mannequin with the example weapon in its
//! right hand, at the hip and aimed, in every stance, seen from the side and from the front
//! three-quarter; and the renderer's end of the oracles of `tests/weapon_hold.rs` (the weapon
//! is drawn where the right hand is, a character that carries nothing is posed as before).
//! The stills are written to `out/m6a-evidence/` (or `GAMECRAFT_OUT_DIR`). The tests skip
//! without a GPU adapter and fail with `GAMECRAFT_REQUIRE_GPU=1`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_project::model::split_glb;
use gamecraft_project::textures::pack_glb;
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::attachments::Socket;
use gamecraft_world::gear::{FirstPerson, Worn};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Launcher, Model, Terrain, TerrainSource,
    WeaponSlot, Weapons, World,
};
use glam::{Mat4, Vec3};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

const BODY: &str = "characters/mannequin.glb";
const WEAPON: &str = "models/example-weapon.glb";

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> Vec<u8> {
    let path = repo().join(path);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

static SERIAL: Mutex<()> = Mutex::new(());

/// The adapter, and a renderer on it with the models of the scene provided.
fn gpu() -> Option<(MutexGuard<'static, ()>, Adapter)> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some((
            guard,
            Adapter {
                device: device.clone(),
                queue: queue.clone(),
            },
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

struct Adapter {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

impl Adapter {
    fn renderer(&self) -> WorldRenderer {
        let mut r = WorldRenderer::new(self.device.clone(), self.queue.clone());
        r.provide_asset(BODY, read("examples/characters/mannequin.glb"));
        r.provide_asset(WEAPON, read("examples/models/example-weapon.glb"));
        r
    }
}

fn save(name: &str, p: &Picture) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR")
        .map_or_else(|| repo().join("out/m6a-evidence"), PathBuf::from);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

fn sockets_of(files: &[(&str, &[u8])]) -> BTreeMap<String, BTreeMap<String, Socket>> {
    files
        .iter()
        .map(|(asset, bytes)| {
            let summary = gamecraft_project::inspect(bytes, &|_: &str| None).unwrap();
            (asset.to_string(), summary.sockets.clone())
        })
        .collect()
}

fn flat() -> (World, gamecraft_world::HeightField) {
    let mut world = World::new("pose", 1);
    let terrain = Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 14.0;
    world.environment.wind_speed_mps = 0.0;
    world.environment.cloud_cover = 0.35;
    (world, hf)
}

fn slot(held: &str) -> WeaponSlot {
    WeaponSlot {
        name: "rifle".into(),
        launcher: Launcher::default(),
        model: Some(WEAPON.into()),
        held_socket: Some(held.into()),
        stowed_socket: Some("back".into()),
        attachments: Vec::new(),
        switch_s: WeaponSlot::DEFAULT_SWITCH_S,
    }
}

/// A soldier at the origin facing -Z with the example weapon in the slot `held_socket` names.
fn soldier(held_socket: &str) -> (World, gamecraft_world::HeightField, EntityId) {
    let (mut world, hf) = flat();
    world.set_model_sockets(sockets_of(&[
        (BODY, &read("examples/characters/mannequin.glb")),
        (WEAPON, &read("examples/models/example-weapon.glb")),
    ]));
    let id = world
        .add_entity(EntityDraft {
            name: "Soldier".into(),
            components: vec![
                Component::Character(Character::default()),
                Component::Model(Model::of(BODY)),
                Component::Weapons(Weapons {
                    slots: vec![slot(held_socket)],
                    active: 0,
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf, id)
}

fn picture(r: &mut WorldRenderer, camera: Camera, time_s: f64) -> Picture {
    r.render(&PictureRequest {
        width: 1280,
        height: 720,
        camera,
        time_s,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

/// The body of a soldier in `upright`, aiming or not, its bore (look) `pitch_deg` up.
fn body(upright: f32, aiming: bool, pitch_deg: f32) -> BodyMotion {
    BodyMotion {
        upright,
        head_pitch_deg: pitch_deg,
        aiming,
        ..BodyMotion::default()
    }
}

/// Pictures of the same state until the clips have faded in; the last is the one kept.
fn settle(r: &mut WorldRenderer, camera: Camera, t0: f64) -> (Picture, f64) {
    let mut t = t0;
    let mut last = picture(r, camera, t);
    for _ in 0..6 {
        t += 0.2;
        last = picture(r, camera, t);
    }
    (last, t)
}

/// Views of a soldier whose stance has its middle at `y` over the ground and `z`: from its
/// right side, and from its front right (three-quarter).
fn views(y: f32, z: f32, distance: f32) -> [(&'static str, Camera); 2] {
    let target = Vec3::new(0.0, y, z);
    let cam = |offset: Vec3| Camera {
        position: (target + offset).to_array().map(f64::from),
        target: target.to_array().map(f64::from),
        fov_y_deg: 38.0,
    };
    [
        ("side", cam(Vec3::new(distance, 0.15, 0.0))),
        (
            "front34",
            cam(Vec3::new(distance * 0.72, 0.35, -distance * 0.72)),
        ),
    ]
}

/// The frame the weapon was drawn at, against the right hand and the left palm: the grip is in
/// the fist, the bore is where the aim says.
fn check_hold(r: &WorldRenderer, id: EntityId, pitch_deg: f32, aimed: bool) {
    let held = r.hold_of(id).expect("the soldier holds the weapon");
    let bore = held.weapon.transform_vector3(Vec3::NEG_Z).normalize();
    println!("bore {:?} report {:?}", bore, held.report);
    assert!(held.report.supported);
    assert!(held.report.right_miss_m < 0.003, "{:?}", held.report);
    // The support palm is on the handguard; prone it may fall a little short, and says so.
    assert!(
        held.report.left_reached || held.report.left_miss_m < 0.03,
        "{:?}",
        held.report
    );
    if aimed {
        check_sight_on_the_eye(held, bore);
        let found = bore.y.asin().to_degrees();
        assert!(
            (found - pitch_deg).abs() < 1.0,
            "the bore is at {found} degrees, the aim at {pitch_deg}"
        );
        assert_eq!(held.report.aim, 1.0);
    } else {
        assert_eq!(held.report.aim, 0.0);
    }
}

/// The example weapon's own `socket_sight` is on the eye's line, ahead of it, within a few
/// centimetres, and no vertex of the weapon is inside the head: the aimed weapon is at the eye,
/// not above the head with its stock through it.
fn check_sight_on_the_eye(held: &gamecraft_render::hold::HeldPose, bore: Vec3) {
    let bytes = read("examples/models/example-weapon.glb");
    let sockets = gamecraft_project::inspect(&bytes, &|_: &str| None)
        .unwrap()
        .sockets;
    let sight = Vec3::from(sockets["sight"].position.map(|v| v as f32));
    let off = held.weapon.transform_point3(sight) - held.report.eye;
    let ahead = off.dot(bore);
    let across = (off - bore * ahead).length();
    println!("sight {ahead:.3} m ahead of the eye, {across:.4} m off its line");
    assert!(
        ahead > 0.0 && ahead < 0.3,
        "the sight is {ahead} m ahead of the eye"
    );
    assert!(across < 0.03, "the sight line is {across} m from the eye");
    let data = gamecraft_render::model::parse(&bytes, &|_: &str| None).unwrap();
    // The head: a sphere behind the eye plane (the eye is at the face; the sight is meant to be
    // ahead of it).
    let centre = held.report.eye - bore * 0.06;
    let inside_head = data
        .prims
        .iter()
        .flat_map(|prim| prim.positions.iter())
        .map(|p| held.weapon.transform_point3(Vec3::from(*p)))
        .filter(|p| (*p - held.report.eye).dot(bore) < 0.0 && (*p - centre).length() < 0.08)
        .count();
    assert_eq!(
        inside_head, 0,
        "{inside_head} weapon vertices are inside the head"
    );
}

/// The mannequin holds the example weapon in the third person: at the hip, aimed, crouched
/// aimed and prone aimed, from the side and the front three-quarter. The weapon is drawn where
/// the right hand is, its bore on the aim's pitch; the stills are the evidence.
#[test]
fn a_soldier_holds_his_weapon_in_every_stance() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mut r = adapter.renderer();
    let (world, hf, id) = soldier("hand_r");
    let problems = r.sync(&world, Some(&hf));
    println!("problems: {problems:?}");
    assert!(
        problems.iter().all(|p| !p.contains("handguard")),
        "{problems:?}"
    );
    let mut t = 0.0;
    let mut stills: Vec<(String, Picture)> = Vec::new();
    for (name, upright, aiming, pitch, y, z, distance) in [
        ("standing-low", 1.0, false, 0.0f32, 0.95, -0.15, 3.0),
        ("standing-aimed", 1.0, true, 8.0, 0.95, -0.15, 3.0),
        ("crouched-aimed", 0.55, true, 8.0, 0.6, -0.2, 2.6),
        ("prone-aimed", 0.2, true, 5.0, 0.3, -0.7, 3.6),
    ] {
        r.set_bodies(BTreeMap::from([(id, body(upright, aiming, pitch))]));
        for (view, camera) in views(y, z, distance) {
            let (still, at) = settle(&mut r, camera, t);
            t = at + 0.2;
            check_hold(&r, id, pitch, aiming);
            save(&format!("{name}-{view}.png"), &still);
            stills.push((format!("{name}-{view}"), still));
        }
    }
    // The pictures differ: the weapon is not drawn the same at the hip and at the shoulder.
    let differing = |a: &Picture, b: &Picture| {
        a.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(b.rgba.as_chunks::<4>().0)
            .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 8))
            .count()
    };
    assert!(differing(&stills[0].1, &stills[2].1) > 3000);
}

/// A weapon on a socket that is not under the right hand (stowed on the back) is not held:
/// the character is posed as one that carries no weapon at all, to the bit; a weapon in the
/// right hand changes the pose.
#[test]
fn what_is_not_in_the_right_hand_is_not_held() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let camera = views(0.95, -0.15, 3.0)[0].1;
    let palette = |world: &World, hf, id: EntityId| {
        let mut r = adapter.renderer();
        r.sync(world, Some(hf));
        r.set_bodies(BTreeMap::from([(id, body(1.0, true, 0.0))]));
        picture(&mut r, camera, 0.0);
        (
            r.hold_of(id).copied(),
            r.character_palette(id).unwrap().to_vec(),
        )
    };
    let (stowed_world, hf, id) = soldier("back");
    let (held, stowed) = palette(&stowed_world, &hf, id);
    assert!(held.is_none(), "a weapon on the back is not held");
    let (mut bare, hf, id) = soldier("back");
    bare.entity_mut(id)
        .unwrap()
        .remove_component("weapons")
        .unwrap();
    let (held, none) = palette(&bare, &hf, id);
    assert!(held.is_none());
    let bits = |p: &[Mat4]| -> Vec<[u32; 16]> {
        p.iter()
            .map(|m| m.to_cols_array().map(f32::to_bits))
            .collect()
    };
    assert_eq!(bits(&stowed), bits(&none), "no weapon in the hand, no hold");
    let (world, hf, id) = soldier("hand_r");
    let (held, in_hand) = palette(&world, &hf, id);
    assert!(held.is_some());
    assert_ne!(
        bits(&in_hand),
        bits(&none),
        "the weapon in the hand changes the pose"
    );
}

// ------------------------------------------------------------------------- gear

const U16: u32 = 5123;
const F32: u32 = 5126;

/// Appends an accessor of `f32` values to a GLB's JSON and binary chunk (a new buffer view at
/// the end of the chunk), and gives its index.
fn accessor(doc: &mut Value, bin: &mut Vec<u8>, kind: &str, count: usize, values: &[f32]) -> usize {
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let view = doc["bufferViews"].as_array().map_or(0, |v| v.len());
    doc["bufferViews"].as_array_mut().unwrap().push(json!({
        "buffer": 0, "byteOffset": bin.len(), "byteLength": values.len() * 4
    }));
    bin.extend(values.iter().flat_map(|v| v.to_le_bytes()));
    let at = doc["accessors"].as_array().map_or(0, |a| a.len());
    let mut a = json!({"bufferView": view, "componentType": F32, "count": count, "type": kind});
    if kind == "VEC3" {
        let mut lo = [f32::MAX; 3];
        let mut hi = [f32::MIN; 3];
        for v in values.chunks(3).take(count) {
            for k in 0..3 {
                lo[k] = lo[k].min(v[k]);
                hi[k] = hi[k].max(v[k]);
            }
        }
        a["min"] = json!(lo);
        a["max"] = json!(hi);
    }
    doc["accessors"].as_array_mut().unwrap().push(a);
    at
}

/// Appends an accessor of unsigned shorts to a GLB's JSON and binary chunk, and gives its index.
fn accessor_u16(
    doc: &mut Value,
    bin: &mut Vec<u8>,
    kind: &str,
    count: usize,
    values: &[u16],
) -> usize {
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let view = doc["bufferViews"].as_array().map_or(0, |v| v.len());
    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    doc["bufferViews"].as_array_mut().unwrap().push(json!({
        "buffer": 0, "byteOffset": bin.len(), "byteLength": bytes.len()
    }));
    bin.extend(bytes);
    let at = doc["accessors"].as_array().map_or(0, |a| a.len());
    doc["accessors"].as_array_mut().unwrap().push(json!({
        "bufferView": view, "componentType": U16, "count": count, "type": kind
    }));
    at
}

/// A box from `lo` to `hi` (24 corners, 12 triangles), every vertex bound to `joint` alone
/// when given (`joint` is a palette row), rigid otherwise; `origin` is taken off the
/// positions (a rigid item's origin is its socket's point). Appends a mesh named `name` to
/// the document and gives the mesh's index.
fn box_mesh(
    doc: &mut Value,
    bin: &mut Vec<u8>,
    name: &str,
    (lo, hi, origin): ([f32; 3], [f32; 3], [f32; 3]),
    (joint, color): (Option<u16>, [f32; 3]),
) -> usize {
    let corners = |lo: [f32; 3], hi: [f32; 3]| -> Vec<[f32; 3]> {
        let mut v = Vec::new();
        for z in [lo[2], hi[2]] {
            for y in [lo[1], hi[1]] {
                for x in [lo[0], hi[0]] {
                    v.push([x - origin[0], y - origin[1], z - origin[2]]);
                }
            }
        }
        v
    };
    let c = corners(lo, hi);
    // Per face its four corners, wound counter-clockwise from outside.
    let faces: [([usize; 4], [f32; 3]); 6] = [
        ([0, 1, 3, 2], [0.0, 0.0, -1.0]),
        ([4, 6, 7, 5], [0.0, 0.0, 1.0]),
        ([0, 4, 5, 1], [-1.0, 0.0, 0.0]),
        ([2, 3, 7, 6], [1.0, 0.0, 0.0]),
        ([0, 2, 6, 4], [0.0, -1.0, 0.0]),
        ([1, 5, 7, 3], [0.0, 1.0, 0.0]),
    ];
    let (mut positions, mut normals, mut indices) = (Vec::new(), Vec::new(), Vec::<u16>::new());
    for (quad, n) in faces {
        let base = u16::try_from(positions.len() / 3).unwrap();
        for &k in &quad {
            positions.extend_from_slice(&c[k]);
            normals.extend_from_slice(&n);
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    let count = positions.len() / 3;
    let position = accessor(doc, bin, "VEC3", count, &positions);
    let normal = accessor(doc, bin, "VEC3", count, &normals);
    let index = accessor_u16(doc, bin, "SCALAR", indices.len(), &indices);
    let mut attributes = json!({"POSITION": position, "NORMAL": normal});
    if let Some(j) = joint {
        // JOINTS_0 as unsigned shorts, WEIGHTS_0 as floats, as the format asks.
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let view = doc["bufferViews"].as_array().map_or(0, |v| v.len());
        let shorts: Vec<u16> = (0..count).flat_map(|_| [j, 0, 0, 0]).collect();
        let bytes: Vec<u8> = shorts.iter().flat_map(|v| v.to_le_bytes()).collect();
        doc["bufferViews"].as_array_mut().unwrap().push(json!({
            "buffer": 0, "byteOffset": bin.len(), "byteLength": bytes.len()
        }));
        bin.extend(bytes);
        let at = doc["accessors"].as_array().map_or(0, |a| a.len());
        doc["accessors"].as_array_mut().unwrap().push(json!({
            "bufferView": view, "componentType": U16, "count": count, "type": "VEC4"
        }));
        attributes["JOINTS_0"] = json!(at);
        let weights: Vec<f32> = (0..count).flat_map(|_| [1.0, 0.0, 0.0, 0.0]).collect();
        attributes["WEIGHTS_0"] = json!(accessor(doc, bin, "VEC4", count, &weights));
    }
    let material = doc["materials"].as_array().map_or(0, |m| m.len());
    doc["materials"].as_array_mut().unwrap().push(json!({
        "name": name, "pbrMetallicRoughness": {"baseColorFactor": [color[0], color[1], color[2], 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.8}
    }));
    let at = doc["meshes"].as_array().map_or(0, |m| m.len());
    doc["meshes"].as_array_mut().unwrap().push(json!({
        "name": name, "primitives": [{"attributes": attributes, "indices": index, "material": material}]
    }));
    at
}

/// A garment skinned on the mannequin's skeleton: the body's joints, skin and sockets, with
/// one olive box of its own over the chest, bound to `spine_03` alone (the body's region
/// meshes are left out). It declares that it hides the wearer's torso.
fn vest() -> Vec<u8> {
    let bytes = read("examples/characters/mannequin.glb");
    let (text, bin) = split_glb(&bytes).unwrap();
    let mut bin = bin.unwrap().to_vec();
    let mut doc: Value = serde_json::from_slice(text).unwrap();
    let spine = doc["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .position(|n| n["name"] == "spine_03")
        .unwrap() as u16;
    doc["animations"] = json!([]);
    doc["meshes"] = json!([]);
    // The body's region nodes go (they show the meshes that are no more): the joints and the
    // sockets stay.
    doc["nodes"].as_array_mut().unwrap().truncate(74 + 8);
    let mesh = box_mesh(
        &mut doc,
        &mut bin,
        "vest",
        ([-0.27, 1.0, -0.21], [0.27, 1.52, 0.12], [0.0; 3]),
        (Some(spine), [0.3, 0.35, 0.2]),
    );
    let node = doc["nodes"].as_array().unwrap().len();
    doc["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "vest", "mesh": mesh, "skin": 0}));
    doc["scenes"][0]["nodes"] = json!([0, node]);
    doc["asset"]["extras"] = json!({"gamecraft": {"gear": {"hides": ["body_torso"]}}});
    // The buffer grew with the vest's accessors.
    doc["buffers"] = json!([{"byteLength": bin.len()}]);
    pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// A rigid helmet: a dark box over the crown of the head, its origin the crown (where the
/// body's `socket_head` is), to mount on `socket_head`.
fn helmet() -> Vec<u8> {
    let mut bin = Vec::new();
    let mut doc = json!({"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [], "meshes": [], "materials": [], "bufferViews": [], "accessors": []});
    let mesh = box_mesh(
        &mut doc,
        &mut bin,
        "helmet",
        ([-0.13, 1.74, -0.17], [0.13, 1.96, 0.08], [0.0, 1.8, -0.046]),
        (None, [0.1, 0.1, 0.1]),
    );
    doc["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "helmet", "mesh": mesh}));
    doc["buffers"] = json!([{"byteLength": bin.len()}]);
    pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

const VEST: &str = "gear/vest.glb";
const HELMET: &str = "gear/helmet.glb";

fn vest_item() -> Worn {
    let mut w = Worn::of(VEST);
    w.id = "vest".into();
    w.slot = "armour".into();
    w.layer = 40;
    w.hides = vec!["body_torso".into()];
    w
}

fn helmet_item() -> Worn {
    let mut w = Worn::of(HELMET);
    w.id = "helmet".into();
    w.slot = "helmet".into();
    w.layer = 50;
    w.mount = "socket_head".into();
    w.first_person = FirstPerson::ThirdOnly;
    w
}

fn gear_renderer(adapter: &Adapter) -> WorldRenderer {
    let mut r = adapter.renderer();
    r.provide_asset(VEST, vest());
    r.provide_asset(HELMET, helmet());
    r
}

/// A soldier at the origin with `wears` on, no weapon.
fn dressed(wears: Vec<Worn>) -> (World, gamecraft_world::HeightField, EntityId) {
    let (mut world, hf) = flat();
    world.set_model_sockets(sockets_of(&[
        (BODY, &read("examples/characters/mannequin.glb")),
        (VEST, &vest()),
        (HELMET, &helmet()),
    ]));
    let mut model = Model::of(BODY);
    model.wears = wears;
    let id = world
        .add_entity(EntityDraft {
            name: "Dressed".into(),
            components: vec![
                Component::Character(Character::default()),
                Component::Model(model),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf, id)
}

/// How many pixels of `a` differ from `b` by more than a little.
fn differing_pixels(a: &Picture, b: &Picture) -> usize {
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 8))
        .count()
}

/// A skinned vest follows the wearer's palette (a second skinned item, nothing said), the
/// regions it hides are not drawn, and a rigid helmet's origin is
/// the body's `socket_head` on the posed body, standing and crouched.
#[test]
fn gear_is_worn_on_the_wearer() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mut r = gear_renderer(&adapter);
    let (bare, hf, _) = dressed(vec![]);
    let (world, _, id) = dressed(vec![vest_item(), helmet_item()]);
    let camera = views(0.95, 0.0, 3.0)[0].1;
    let problems = r.sync(&bare, Some(&hf));
    picture(&mut r, camera, 0.0);
    let problems_bare = problems.len();
    let problems = r.sync(&world, Some(&hf));
    println!("dressed: {problems:?}");
    assert_eq!(
        problems.len(),
        problems_bare,
        "gear on the rig says nothing: {problems:?}"
    );
    picture(&mut r, camera, 0.0);
    assert_eq!(r.skinned_items(), 2, "the body's item and the vest's");
    // Hidden regions are not drawn: a worn item that hides every region of the body leaves
    // much less of it in the picture (the vest box and its shadow stay).
    let mut everything = vest_item();
    everything.hides = [
        "foot_l",
        "foot_r",
        "forearm_l",
        "forearm_r",
        "hand_l",
        "hand_r",
        "head",
        "neck",
        "pelvis",
        "shin_l",
        "shin_r",
        "thigh_l",
        "thigh_r",
        "torso",
        "upperarm_l",
        "upperarm_r",
    ]
    .map(|r| format!("body_{r}"))
    .to_vec();
    let (hidden_world, _, _) = dressed(vec![everything]);
    r.sync(&hidden_world, Some(&hf));
    let hidden_view = picture(&mut r, camera, 0.0);
    let (empty_world, _) = flat();
    r.sync(&empty_world, Some(&hf));
    let nothing = picture(&mut r, camera, 0.0);
    r.sync(&bare, Some(&hf));
    let plain_view = picture(&mut r, camera, 0.0);
    let covered = |p: &Picture| differing_pixels(p, &nothing);
    println!(
        "covered: bare {} hidden {}",
        covered(&plain_view),
        covered(&hidden_view)
    );
    assert!(
        covered(&hidden_view) * 10 < covered(&plain_view) * 7,
        "hidden regions are not drawn: {} against {}",
        covered(&hidden_view),
        covered(&plain_view)
    );
    r.sync(&world, Some(&hf));
    // The helmet is on `socket_head`, in the stance of the body.
    let head = world.all_model_sockets()[BODY]["head"]
        .position
        .map(|v| v as f32);
    for (upright, drop) in [(1.0, 0.0), (0.55, 0.3)] {
        r.set_bodies(BTreeMap::from([(id, body(upright, false, 0.0))]));
        let (still, _) = settle(&mut r, camera, 0.0);
        let at = r
            .worn_frame_of(id, 1)
            .expect("the helmet is drawn")
            .w_axis
            .truncate();
        println!("helmet at {at:?} for upright {upright}, head socket {head:?}");
        if upright == 1.0 {
            assert!(
                (at - Vec3::from(head)).length() < 0.04,
                "the helmet's origin {at:?} is not on socket_head {head:?}"
            );
        } else {
            assert!(
                at.y < head[1] - drop * 0.5,
                "the helmet came down with the head: {at:?}"
            );
        }
        assert!(
            r.worn_frame_of(id, 0).is_none(),
            "a skinned item has no socket frame"
        );
        save(&format!("gear-minimal-{upright}.png"), &still);
    }
}

/// `first_person: third_only` gear is not drawn for the character the view is through; what is
/// `both` stays; the helmet is back when the view leaves the character.
#[test]
fn third_only_gear_is_not_drawn_in_the_first_person() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mut r = gear_renderer(&adapter);
    let (world, hf, id) = dressed(vec![vest_item(), helmet_item()]);
    let camera = views(0.95, 0.0, 3.0)[0].1;
    r.sync(&world, Some(&hf));
    picture(&mut r, camera, 0.0);
    assert!(r.worn_frame_of(id, 1).is_some());
    r.set_hidden_character(Some(id));
    r.sync(&world, Some(&hf));
    picture(&mut r, camera, 0.1);
    assert!(
        r.worn_frame_of(id, 1).is_none(),
        "the helmet is not in his own view"
    );
    r.set_hidden_character(None);
    r.sync(&world, Some(&hf));
    picture(&mut r, camera, 0.2);
    assert!(r.worn_frame_of(id, 1).is_some());
}

/// A model that is not skinned on the rig, worn on the skeleton, is drawn as it is and named.
#[test]
fn gear_that_does_not_fit_the_rig_is_named() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mut r = gear_renderer(&adapter);
    let mut wrong = helmet_item();
    wrong.mount = "skeleton".into();
    let (world, hf, _) = dressed(vec![wrong]);
    let problems = r.sync(&world, Some(&hf));
    println!("{problems:?}");
    assert!(
        problems
            .iter()
            .any(|p| p.contains(HELMET) && p.contains("worn on the skeleton")),
        "{problems:?}"
    );
    // Two items in one slot: the second is not worn, and said.
    let mut twin = vest_item();
    twin.id = "twin".into();
    let (world, hf, _) = dressed(vec![vest_item(), twin]);
    let problems = r.sync(&world, Some(&hf));
    assert!(
        problems.iter().any(|p| p.contains("`twin` is not worn")),
        "{problems:?}"
    );
}

/// A second weapon, a launcher: a rigid tube on its bore from the stock's end (35 cm behind
/// the origin) to 80 cm ahead of it, its grip under the origin and its sight point 12 cm over
/// it, a handguard socket 20 cm ahead: other places than the example weapon's, so it is held
/// in another pose.
fn tube() -> Vec<u8> {
    let mut bin = Vec::new();
    let mut doc = json!({"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [], "meshes": [], "materials": [], "bufferViews": [], "accessors": []});
    let mesh = box_mesh(
        &mut doc,
        &mut bin,
        "tube",
        ([-0.025, -0.025, -0.8], [0.025, 0.025, 0.35], [0.0; 3]),
        (None, [0.2, 0.2, 0.2]),
    );
    doc["scenes"][0]["nodes"] = json!([0, 1, 2, 3, 4]);
    let nodes = doc["nodes"].as_array_mut().unwrap();
    nodes.push(json!({"name": "tube", "mesh": mesh}));
    for (name, at) in [
        ("socket_grip_r", [0.0, -0.02, 0.12]),
        ("socket_handguard", [0.0, -0.02, -0.2]),
        ("socket_sight", [0.0, 0.12, 0.25]),
        ("socket_muzzle", [0.0, 0.0, -0.8]),
    ] {
        nodes.push(json!({"name": name, "translation": at}));
    }
    doc["buffers"] = json!([{"byteLength": bin.len()}]);
    pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

const TUBE: &str = "gear/tube.glb";

/// A soldier at the origin facing -Z with a weapon in each of two slots, both held at the
/// right hand and stowed on the back: `slots` says which weapon each holds; the slot
/// `active` is in its hands.
fn gunner(slots: [&str; 2], active: usize) -> (World, gamecraft_world::HeightField, EntityId) {
    let (mut world, hf) = flat();
    world.set_model_sockets(sockets_of(&[
        (BODY, &read("examples/characters/mannequin.glb")),
        (WEAPON, &read("examples/models/example-weapon.glb")),
        (TUBE, &tube()),
    ]));
    let id = world
        .add_entity(EntityDraft {
            name: "Gunner".into(),
            components: vec![
                Component::Character(Character::default()),
                Component::Model(Model::of(BODY)),
                Component::Weapons(Weapons {
                    slots: slots
                        .iter()
                        .map(|model| WeaponSlot {
                            name: (*model).to_owned(),
                            launcher: Launcher::default(),
                            model: Some((*model).to_owned()),
                            held_socket: Some("hand_r".into()),
                            stowed_socket: Some("back".into()),
                            attachments: Vec::new(),
                            switch_s: WeaponSlot::DEFAULT_SWITCH_S,
                        })
                        .collect(),
                    active,
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf, id)
}

/// Writes a still under `out/slots-evidence/`.
fn evidence(name: &str, p: &Picture) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || repo().join("out/slots-evidence"),
        |d| PathBuf::from(d).join("slots-evidence"),
    );
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

/// The frame the weapon of the soldier of `world` was drawn at, standing, aiming level,
/// after the clips faded in, with `hands` saying its slots; the still goes to `still` when
/// given. A renderer of its own each time, so the clips start from the same frame for every
/// pose compared.
fn weapon_frame(
    adapter: &Adapter,
    world: &World,
    hf: &gamecraft_world::HeightField,
    id: EntityId,
    hands: gamecraft_render::held::Hands,
    camera: Camera,
    still: Option<&str>,
) -> Mat4 {
    let mut r = adapter.renderer();
    r.provide_asset(TUBE, tube());
    let problems = r.sync(world, Some(hf));
    // The body's own notes (the prone clips it lacks) are not this test's.
    assert!(problems.iter().all(|p| !p.contains(TUBE)), "{problems:?}");
    r.set_bodies(BTreeMap::from([(id, body(1.0, true, 0.0))]));
    r.set_hands(BTreeMap::from([(id, hands)]));
    let (picture, _) = settle(&mut r, camera, 0.0);
    if let Some(name) = still {
        evidence(name, &picture);
    }
    r.hold_of(id).expect("the soldier holds a weapon").weapon
}

/// How far two frames are apart: the largest difference of their columns.
fn frames_apart(a: Mat4, b: Mat4) -> f32 {
    a.to_cols_array()
        .iter()
        .zip(b.to_cols_array())
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f32::max)
}

/// The pose follows the switch between two slots: over a switch from the rifle (the example
/// weapon) to the launcher the drawn weapon is the rifle's, lowered as far as the switch
/// lowers it, until the half, and the launcher's after it: each on the frame the same weapon
/// has alone in the hands, lowered as far. The two are held in different poses.
#[test]
fn the_weapon_pose_follows_the_switch() {
    use gamecraft_render::held::{Hands, Switch};
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let (both, hf, id) = gunner([WEAPON, TUBE], 1);
    let camera = views(0.95, 0.0, 3.0)[0].1;
    let alone = |slot: usize, progress: f64, still: Option<&str>| {
        // The weapon alone in the hands, lowered as far as the switch lowers it.
        let (world, hf, id) = gunner([WEAPON, TUBE], slot);
        weapon_frame(
            &adapter,
            &world,
            &hf,
            id,
            Hands {
                active: slot,
                switching: Some(Switch {
                    from: slot,
                    to: slot,
                    progress,
                }),
            },
            camera,
            still,
        )
    };
    let rifle = alone(0, 0.0, Some("third-person-pose-rifle.png"));
    let launcher = alone(1, 0.0, Some("third-person-pose-launcher.png"));
    let apart = frames_apart(rifle, launcher);
    println!("the two weapons are held {apart} apart");
    assert!(apart > 0.01, "the two weapons are held alike");
    for (progress, held, still) in [
        (0.25, 0, "third-person-pose-quarter.png"),
        (0.75, 1, "third-person-pose-three-quarters.png"),
    ] {
        let mine = weapon_frame(
            &adapter,
            &both,
            &hf,
            id,
            Hands {
                active: 1,
                switching: Some(Switch {
                    from: 0,
                    to: 1,
                    progress,
                }),
            },
            camera,
            Some(still),
        );
        let theirs = alone(held, progress, None);
        let apart = frames_apart(mine, theirs);
        println!("at {progress}: slot {held}'s pose, {apart} apart");
        assert!(
            apart < 1e-4,
            "at {progress}: the pose is not slot {held}'s: {mine:?} against {theirs:?}"
        );
        let other = if held == 0 { launcher } else { rifle };
        let apart_other = frames_apart(mine, other);
        assert!(
            apart_other > 0.01,
            "at {progress}: the pose is the other weapon's"
        );
    }
}

/// The picture never feeds the simulation: a run of a holding, aiming character ends on the
/// same state hash whether or not a renderer drew it (with its body from the simulation) on
/// the way; the weapon is held and raised in the picture all the same.
#[test]
fn drawing_a_holding_soldier_leaves_the_state_hash_alone() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let run = |mut renderer: Option<&mut WorldRenderer>| -> (u64, bool) {
        let (world, hf, id) = soldier("hand_r");
        let mut sim = gamecraft_sim::Sim::new(world).unwrap();
        let input = gamecraft_sim::Input {
            forward: 0.5,
            aiming: true,
            pitch_deg: 6.0,
            lean: 0.4,
            ..gamecraft_sim::Input::default()
        };
        let camera = views(0.95, -0.15, 3.0)[0].1;
        let mut raised = false;
        for tick in 0..40u32 {
            sim.set_input(id, input.clone()).unwrap();
            sim.step(1);
            if let Some(r) = renderer.as_deref_mut() {
                r.sync(sim.world(), Some(&hf));
                r.set_bodies(BTreeMap::from([(id, body(1.0, input.aiming, 6.0))]));
                picture(r, camera, f64::from(tick) * 0.05);
                raised |= r.hold_of(id).is_some_and(|h| h.report.aim > 0.99);
            }
        }
        (sim.state_hash(), raised)
    };
    let (plain, _) = run(None);
    let mut r = adapter.renderer();
    let (drawn, raised) = run(Some(&mut r));
    assert!(raised, "the weapon was raised in the picture");
    assert_eq!(plain, drawn, "drawing changed the state hash");
}

/// A soldier in the game's kit with the game's rifles (read-only, from the game's repository:
/// `GAMECRAFT_SALVO_PACKS` names its `packs/` folder (relative to the repository's root, or absolute); nothing of it is copied here). The
/// rifleman's default loadout, as the pack's `items.json` lists it, is the worn list as it
/// is. Low ready and aimed, from the side and the front three-quarter; the stills are the
/// evidence. Skips when the variable is not set.
#[test]
fn a_soldier_in_the_games_kit_holds_the_games_rifles() {
    let Some(packs) = std::env::var_os("GAMECRAFT_SALVO_PACKS").map(|p| repo().join(p)) else {
        println!("skipping: GAMECRAFT_SALVO_PACKS is not set");
        return;
    };
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    // The game's `dist/` folders are called `d/` in the copy a build host is given (a
    // `.gitignore` of this repository skips `dist/`): either is read.
    let file = |rel: &str| -> Vec<u8> {
        std::fs::read(packs.join(rel))
            .or_else(|_| std::fs::read(packs.join(rel.replace("dist/", "d/"))))
            .unwrap_or_else(|e| panic!("{rel}: {e}"))
    };
    let items: Value = serde_json::from_slice(&file("gear/usmc-2004/items.json")).unwrap();
    let loadout = [
        "mccuu_trousers",
        "mccuu_coat",
        "otv",
        "combat_boots_tan",
        "gloves_tan",
        "lwh_helmet",
    ];
    let mut wears: Vec<Worn> = Vec::new();
    for id in loadout {
        let item = items["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == id)
            .unwrap();
        wears.push(serde_json::from_value(item.clone()).unwrap());
    }
    for (rifle, file_name) in [("carbine", "carbine"), ("akm", "akm")] {
        let weapon = file(&format!(
            "weapons/{rifle}/dist/{name}.glb",
            name = file_name
        ));
        let asset = format!("weapons/{rifle}.glb");
        let mut r = adapter.renderer();
        let mut files: Vec<(String, Vec<u8>)> = vec![(asset.clone(), weapon)];
        for w in &wears {
            let mut meshes = vec![w.mesh.clone()];
            meshes.extend(w.variants.values().cloned());
            for mesh in meshes {
                files.push((mesh.clone(), file(&format!("gear/usmc-2004/{mesh}"))));
            }
        }
        for (path, bytes) in &files {
            r.provide_asset(path, bytes.clone());
        }
        let (mut world, hf) = flat();
        let mut measured: Vec<(&str, &[u8])> = vec![(BODY, &[])];
        let body_bytes = read("examples/characters/mannequin.glb");
        measured[0].1 = &body_bytes;
        for (path, bytes) in &files {
            measured.push((path.as_str(), bytes.as_slice()));
        }
        world.set_model_sockets(sockets_of(&measured));
        let mut model = Model::of(BODY);
        model.wears = wears.clone();
        let mut slot = slot("hand_r");
        slot.model = Some(asset.clone());
        let id = world
            .add_entity(EntityDraft {
                name: "Rifleman".into(),
                components: vec![
                    Component::Character(Character::default()),
                    Component::Model(model),
                    Component::Weapons(Weapons {
                        slots: vec![slot],
                        active: 0,
                    }),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        let problems = r.sync(&world, Some(&hf));
        println!("{rifle}: problems {problems:?}");
        let mut t = 0.0;
        for (name, upright, aiming, pitch, y, z, distance) in [
            ("low", 1.0, false, 0.0f32, 0.95, -0.15, 3.0),
            ("aimed", 1.0, true, 5.0, 0.95, -0.15, 3.0),
            ("crouched-aimed", 0.55, true, 5.0, 0.6, -0.2, 2.6),
        ] {
            r.set_bodies(BTreeMap::from([(id, body(upright, aiming, pitch))]));
            for (view, camera) in views(y, z, distance) {
                let (still, at) = settle(&mut r, camera, t);
                t = at + 0.2;
                let held = r.hold_of(id).expect("the rifle is held");
                println!("{rifle} {name} {view}: {:?}", held.report);
                save(&format!("kit-{rifle}-{name}-{view}.png"), &still);
            }
        }
    }
}
