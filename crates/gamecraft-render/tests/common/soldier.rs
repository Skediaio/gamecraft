//! A soldier of the mannequin (`examples/characters/mannequin.glb`) at the origin facing -Z
//! with the example weapon (`examples/models/example-weapon.glb`) in its right hand, in the
//! third person, and the gear worn on it: the adapter and a renderer with the models provided,
//! a flat world, the views from the side and from the front three-quarter, pictures of 1280x720
//! and the stills written as evidence, the hold checked against the hands and the eye, and the
//! vest, the helmet and a second weapon built in code. Shared by `tests/weapon_pose.rs`,
//! `tests/weapon_pose_switch.rs`, `tests/picture_state_hash.rs` and the gear of a wearer
//! (`tests/gear_worn.rs`, `tests/helmet_look.rs`, `tests/gear_poses.rs` and what they share,
//! `common/gear.rs`; until 2026-12-06 one file, `tests/pose_gear.rs`). With the adapter of [`gpu`]: a test
//! takes it and keeps the guard for its whole life, so the tests of a binary draw one at a
//! time; it is `None` without an adapter (and panics with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use super::glb::box_mesh;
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

pub const BODY: &str = "characters/mannequin.glb";

pub const WEAPON: &str = "models/example-weapon.glb";

pub fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn read(path: &str) -> Vec<u8> {
    let path = repo().join(path);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

static SERIAL: Mutex<()> = Mutex::new(());

/// The adapter, and a renderer on it with the models of the scene provided.
pub fn gpu() -> Option<(MutexGuard<'static, ()>, Adapter)> {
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

pub struct Adapter {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

impl Adapter {
    pub fn renderer(&self) -> WorldRenderer {
        let mut r = WorldRenderer::new_for_stills(self.device.clone(), self.queue.clone());
        r.provide_asset(BODY, read("examples/characters/mannequin.glb"));
        r.provide_asset(WEAPON, read("examples/models/example-weapon.glb"));
        r
    }
}

pub fn save(name: &str, p: &Picture) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR")
        .map_or_else(|| repo().join("out/m6a-evidence"), PathBuf::from);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

pub fn sockets_of(files: &[(&str, &[u8])]) -> BTreeMap<String, BTreeMap<String, Socket>> {
    files
        .iter()
        .map(|(asset, bytes)| {
            let summary = gamecraft_project::inspect(bytes, &|_: &str| None).unwrap();
            (asset.to_string(), summary.sockets.clone())
        })
        .collect()
}

pub fn flat() -> (World, gamecraft_world::HeightField) {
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

pub fn slot(held: &str) -> WeaponSlot {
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
pub fn soldier(held_socket: &str) -> (World, gamecraft_world::HeightField, EntityId) {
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

pub fn picture(r: &mut WorldRenderer, camera: Camera, time_s: f64) -> Picture {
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
pub fn body(upright: f32, aiming: bool, pitch_deg: f32) -> BodyMotion {
    BodyMotion {
        upright,
        head_pitch_deg: pitch_deg,
        aiming,
        ..BodyMotion::default()
    }
}

/// The same state until the clips have faded in, then its picture. The clock runs without
/// drawing (`WorldRenderer::advance`): a 1280x720 picture costs some 18 s on a hosted runner's
/// software adapter, and six of them were drawn only to be thrown away until 2026-12-07.
pub fn settle(r: &mut WorldRenderer, camera: Camera, t0: f64) -> (Picture, f64) {
    let mut t = t0;
    r.advance(camera, t).unwrap();
    for _ in 0..5 {
        t += 0.2;
        r.advance(camera, t).unwrap();
    }
    t += 0.2;
    (picture(r, camera, t), t)
}

/// Views of a soldier whose stance has its middle at `y` over the ground and `z`: from its
/// right side, and from its front right (three-quarter).
pub fn views(y: f32, z: f32, distance: f32) -> [(&'static str, Camera); 2] {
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
pub fn check_hold(r: &WorldRenderer, id: EntityId, pitch_deg: f32, aimed: bool) {
    let held = r.hold_of(id).expect("the soldier holds the weapon");
    let bore = held.weapon.transform_vector3(Vec3::NEG_Z).normalize();
    println!("bore {:?} report {:?}", bore, held.report);
    assert!(held.report.supported);
    assert!(held.report.right_miss_m < 0.003, "{:?}", held.report);
    // The support palm is on the handguard; prone it may fall a little short, and says so:
    // 3.7 cm aiming 5 degrees up since the prone stance lies on the ground as high as its
    // chest is thick (the stance lay in the ground when it was 3 cm).
    assert!(
        held.report.left_reached || held.report.left_miss_m < 0.04,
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
pub fn helmet() -> Vec<u8> {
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

pub const HELMET: &str = "gear/helmet.glb";

pub fn vest_item() -> Worn {
    let mut w = Worn::of(VEST);
    w.id = "vest".into();
    w.slot = "armour".into();
    w.layer = 40;
    w.hides = vec!["body_torso".into()];
    w
}

pub fn helmet_item() -> Worn {
    let mut w = Worn::of(HELMET);
    w.id = "helmet".into();
    w.slot = "helmet".into();
    w.layer = 50;
    w.mount = "socket_head".into();
    w.first_person = FirstPerson::ThirdOnly;
    w
}

pub fn gear_renderer(adapter: &Adapter) -> WorldRenderer {
    let mut r = adapter.renderer();
    r.provide_asset(VEST, vest());
    r.provide_asset(HELMET, helmet());
    r
}

/// A soldier at the origin with `wears` on, no weapon.
pub fn dressed(wears: Vec<Worn>) -> (World, gamecraft_world::HeightField, EntityId) {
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
pub fn differing_pixels(a: &Picture, b: &Picture) -> usize {
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 8))
        .count()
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

pub const TUBE: &str = "gear/tube.glb";

/// A soldier at the origin facing -Z with a weapon in each of two slots, both held at the
/// right hand and stowed on the back: `slots` says which weapon each holds; the slot
/// `active` is in its hands.
pub fn gunner(slots: [&str; 2], active: usize) -> (World, gamecraft_world::HeightField, EntityId) {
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
pub fn weapon_frame(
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
pub fn frames_apart(a: Mat4, b: Mat4) -> f32 {
    a.to_cols_array()
        .iter()
        .zip(b.to_cols_array())
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f32::max)
}
