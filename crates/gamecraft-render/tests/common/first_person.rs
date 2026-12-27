//! The first person of a soldier of the mannequin (`examples/characters/mannequin.glb`) with
//! the example weapon, which declares its sight: the adapter, a renderer with the models
//! provided, and the same with the body, the gear and the weapon in id colours; a flat world;
//! the views through the soldier's eyes and from its side; the first person set up as the
//! window does, and pictures of 1280x720 until the clips have faded in; gear built in code (a
//! carrier, helmets, gloves, a garment that hides the whole body); the hands checked against
//! the weapon; the sight's point; and what the pixels of an id picture show. Shared by
//! `tests/first_person_body.rs`, `tests/first_person_view.rs` and
//! `tests/first_person_stills.rs` (until 2026-12-06 one file, `tests/first_person_arms.rs`).
//! With the adapter of [`gpu`]: a test takes it and keeps the guard for its whole life, so the
//! tests of a binary draw one at a time; it is `None` without an adapter (and panics with
//! `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    clippy::type_complexity
)]

use super::glb::box_mesh;
use gamecraft_project::model::split_glb;
use gamecraft_project::textures::pack_glb;
use gamecraft_render::held::Held;
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::attachments::Socket;
use gamecraft_world::gear::{FirstPerson, Worn};
use gamecraft_world::held::HeldModels;
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Launcher, Model, Terrain, TerrainSource,
    WeaponSlot, Weapons, World,
};
use glam::DVec3;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

pub const BODY: &str = "characters/mannequin.glb";

pub const WEAPON: &str = "models/example-weapon.glb";

pub const VEST: &str = "gear/vest.glb";

pub const HELMET_SKINNED: &str = "gear/helmet-skinned.glb";

pub const HELMET_RIGID: &str = "gear/helmet-rigid.glb";

pub const GLOVES: &str = "gear/gloves.glb";

/// A garment that hides every region of the wearer's body (the mannequin's 16) and draws
/// nothing of its own that the viewer could see: with it, the first person shows the weapon
/// alone, through the same pose as with the body.
const CONCEAL: &str = "gear/conceal.glb";

/// The id colours of the body, of the gear and of the weapon in the id pictures
/// ([`Adapter::renderer_ids`]): their colour as emissive light over black.
const BODY_ID: [f32; 3] = [1.0, 0.0, 1.0];

const GEAR_ID: [f32; 3] = [0.0, 1.0, 0.0];

const WEAPON_ID: [f32; 3] = [1.0, 0.25, 0.0];

/// Half the width of the window round the sight's point in the aimed first-person picture, in
/// pixels of a 1280x720 picture at 70 degrees: 2.5% of the width and 3.5 degrees, more than
/// twice the angular radius of a sight aperture of 1 cm at the hold's relief of 0.2 m. The
/// rear sight and the front post lie in it, and the target a shooter sees through them. A
/// wider window (64 px, 7 degrees) takes in the support hand on the handguard, which is the
/// weapon file's `socket_handguard` to place (see the report).
pub const SIGHT_WINDOW_PX: f64 = 32.0;

/// The most of the frame the viewer's own body and gear may cover at the hip and lowered,
/// as a share of the pixels: what a first person of a weapon carried low looks like in a
/// game one can play (the hands and the forearms from the lower corners, no more).
pub const COVER_MAX_SHARE: f64 = 0.20;

pub const W: u32 = 1280;

pub const H: u32 = 720;

/// The eye of the character, level, looking north (`-Z`): where a view through its eyes is
/// taken, as the simulation keeps it (`Character::default`).
const EYE: [f64; 3] = [0.0, 1.65, 0.0];

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn read(path: &str) -> Vec<u8> {
    let path = repo().join(path);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn out_dir() -> PathBuf {
    std::env::var_os("GAMECRAFT_OUT_DIR")
        .map_or_else(|| repo().join("out/arms-evidence"), PathBuf::from)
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

/// How a renderer of these tests is made: as the window's ([`WorldRenderer::new`], the live
/// view's pipelines first) or for pictures alone ([`WorldRenderer::new_for_stills`]).
#[derive(Clone, Copy, Debug)]
pub enum Start {
    Window,
    Stills,
}

impl Adapter {
    /// A renderer with the mannequin, the weapon and the gear of these tests provided, made
    /// for pictures ([`WorldRenderer::new_for_stills`]): one set of pipelines, where a
    /// window's renderer compiles two (2026-12-07). The pictures are the same to the byte
    /// (`tests/stills_first.rs`).
    pub fn renderer(&self) -> WorldRenderer {
        self.renderer_started(Start::Stills)
    }

    /// [`Adapter::renderer`], made for `start`.
    pub fn renderer_started(&self, start: Start) -> WorldRenderer {
        let mut r = match start {
            Start::Window => WorldRenderer::new_for_stills(self.device.clone(), self.queue.clone()),
            Start::Stills => WorldRenderer::new_for_stills(self.device.clone(), self.queue.clone()),
        };
        r.provide_asset(BODY, read("examples/characters/mannequin.glb"));
        r.provide_asset(WEAPON, weapon());
        r.provide_asset(VEST, vest(&[]));
        r.provide_asset(HELMET_SKINNED, helmet_skinned());
        r.provide_asset(HELMET_RIGID, helmet_rigid());
        r.provide_asset(GLOVES, gloves());
        r.provide_asset(CONCEAL, conceal());
        r
    }

    /// The same with the body, the gear and the weapon each in an id colour (black, and
    /// their colour as emissive light, whatever falls on them): the body magenta, the gear
    /// green, the weapon orange. The world is as in any picture.
    pub fn renderer_ids(&self) -> WorldRenderer {
        let mut r = WorldRenderer::new_for_stills(self.device.clone(), self.queue.clone());
        r.provide_asset(
            BODY,
            id_colours(&read("examples/characters/mannequin.glb"), BODY_ID),
        );
        r.provide_asset(WEAPON, id_colours(&weapon(), WEAPON_ID));
        r.provide_asset(VEST, id_colours(&vest(&[]), GEAR_ID));
        r.provide_asset(HELMET_SKINNED, id_colours(&helmet_skinned(), GEAR_ID));
        r.provide_asset(HELMET_RIGID, id_colours(&helmet_rigid(), GEAR_ID));
        r.provide_asset(CONCEAL, id_colours(&conceal(), GEAR_ID));
        r.provide_asset(GLOVES, id_colours(&gloves(), GEAR_ID));
        r
    }
}

pub fn save(name: &str, p: &Picture) {
    let dir = out_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

/// The example weapon as a pack hands it to the first person: its file declares the sight it
/// is aimed on, its `socket_sight` (`extras.gamecraft.hold`, `design/held-weapon.md`). Without
/// that the held view aims a weapon on the default sight line, 7 cm over its origin (it does
/// not fall back to `socket_sight` as the third person's pose does). For this weapon that line
/// runs through the receiver, 11 cm under its rear sight: the weapon rides that much high and
/// the hand on its grip is on the line, in the window round it (502 pixels of the body there
/// on the default line, where this test has none).
pub fn weapon() -> Vec<u8> {
    let bytes = read("examples/models/example-weapon.glb");
    let (text, bin) = split_glb(&bytes).unwrap();
    let mut doc: Value = serde_json::from_slice(text).unwrap();
    let receiver = doc["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .position(|n| n["name"] == "receiver_LOD0")
        .unwrap();
    doc["nodes"][receiver]["extras"] = json!({"gamecraft": {"hold": {"sight": "socket_sight"}}});
    pack_glb(&serde_json::to_vec(&doc).unwrap(), bin).unwrap()
}

/// What the host measures in the models, as the window hands it to the world: the sockets
/// ([`World::set_model_sockets`]) and what the first person holds ([`World::set_model_holds`]).
pub fn measured(
    files: &[(&str, &[u8])],
) -> (BTreeMap<String, BTreeMap<String, Socket>>, HeldModels) {
    let mut sockets = BTreeMap::new();
    let mut held = HeldModels::new();
    for (asset, bytes) in files {
        let summary = gamecraft_project::inspect(bytes, &|_: &str| None).unwrap();
        assert!(
            summary.warnings().is_empty(),
            "{asset}: {:?}",
            summary.warnings()
        );
        sockets.insert((*asset).to_string(), summary.sockets.clone());
        if !summary.held.is_empty() {
            held.insert((*asset).to_string(), summary.held);
        }
    }
    (sockets, held)
}

/// Every material of a GLB black and `color` as emissive light: an id colour, whatever the
/// light.
pub fn id_colours(bytes: &[u8], color: [f32; 3]) -> Vec<u8> {
    id_colours_of(bytes, color, &[])
}

/// [`id_colours`]: every material `color`, and the meshes of the nodes named in `regions`
/// (each with its own colour) another.
pub fn id_colours_of(bytes: &[u8], color: [f32; 3], regions: &[(&str, [f32; 3])]) -> Vec<u8> {
    let (text, bin) = split_glb(bytes).unwrap();
    let mut doc: Value = serde_json::from_slice(text).unwrap();
    for m in doc["materials"].as_array_mut().unwrap() {
        m["pbrMetallicRoughness"]["baseColorFactor"] = json!([0.0, 0.0, 0.0, 1.0]);
        m["pbrMetallicRoughness"]["metallicFactor"] = json!(0.0);
        m["emissiveFactor"] = json!(color);
    }
    for (name, color) in regions {
        let mesh = doc["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["name"] == *name)
            .and_then(|n| n["mesh"].as_u64())
            .unwrap_or_else(|| panic!("a node `{name}` with a mesh"));
        let material = doc["materials"].as_array().unwrap().len();
        doc["materials"].as_array_mut().unwrap().push(json!({
            "pbrMetallicRoughness": {"baseColorFactor": [0.0, 0.0, 0.0, 1.0], "metallicFactor": 0.0},
            "emissiveFactor": color,
        }));
        for p in doc["meshes"][mesh as usize]["primitives"]
            .as_array_mut()
            .unwrap()
        {
            p["material"] = json!(material);
        }
    }
    pack_glb(&serde_json::to_vec(&doc).unwrap(), bin).unwrap()
}

fn flat() -> (World, gamecraft_world::HeightField) {
    let mut world = World::new("arms", 1);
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
    world.environment.cloud_cover = 0.0;
    (world, hf)
}

/// A garment skinned on the mannequin's skeleton: the body's joints, skin and sockets, with
/// boxes of its own, each bound to one joint (`name`, `lo` and `hi` in the model's rest axes,
/// the joint's name, a colour). `hides` names the regions of the wearer it hides.
fn garment(
    name: &str,
    hides: &[&str],
    boxes: &[(&str, [f32; 3], [f32; 3], &str, [f32; 3])],
) -> Vec<u8> {
    let bytes = read("examples/characters/mannequin.glb");
    let (text, bin) = split_glb(&bytes).unwrap();
    let mut bin = bin.unwrap().to_vec();
    let mut doc: Value = serde_json::from_slice(text).unwrap();
    let joints: Vec<u16> = boxes
        .iter()
        .map(|(_, _, _, on, _)| {
            doc["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .position(|n| n["name"] == *on)
                .unwrap() as u16
        })
        .collect();
    doc["animations"] = json!([]);
    doc["meshes"] = json!([]);
    // The body's region nodes go (they show the meshes that are no more): the joints and the
    // sockets stay.
    doc["nodes"].as_array_mut().unwrap().truncate(74 + 8);
    let mut meshes = Vec::new();
    for ((mesh, lo, hi, _, color), joint) in boxes.iter().zip(joints) {
        meshes.push(box_mesh(
            &mut doc,
            &mut bin,
            mesh,
            (*lo, *hi, [0.0; 3]),
            (Some(joint), *color),
        ));
    }
    // The scene: the skeleton's root, and each box as a node of its own with the body's skin.
    let mut scene = vec![json!(0)];
    for (at, mesh) in meshes.into_iter().enumerate() {
        let node = doc["nodes"].as_array().unwrap().len();
        doc["nodes"].as_array_mut().unwrap().push(json!({
            "name": format!("{name}-{at}"), "mesh": mesh, "skin": 0
        }));
        scene.push(json!(node));
    }
    doc["scenes"][0]["nodes"] = json!(scene);
    doc["asset"]["extras"] = json!({"gamecraft": {"gear": {"hides": hides}}});
    // The buffer grew with the boxes' accessors.
    doc["buffers"] = json!([{"byteLength": bin.len()}]);
    pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

pub const OLIVE: [f32; 3] = [0.3, 0.35, 0.2];

const TAN: [f32; 3] = [0.75, 0.6, 0.4];

const DARK: [f32; 3] = [0.1, 0.1, 0.1];

/// A plate carrier: an olive box over the chest and the back, bound to `spine_03`.
pub fn vest(hides: &[&str]) -> Vec<u8> {
    garment(
        "vest",
        hides,
        &[(
            "carrier",
            [-0.27, 1.0, -0.21],
            [0.27, 1.52, 0.12],
            "spine_03",
            OLIVE,
        )],
    )
}

/// A helmet skinned to the head: a dark box over the crown, bound to `head`.
fn helmet_skinned() -> Vec<u8> {
    garment(
        "helmet",
        &[],
        &[(
            "shell",
            [-0.1, 1.72, -0.16],
            [0.1, 1.92, 0.07],
            "head",
            DARK,
        )],
    )
}

/// A rigid helmet: a dark box over the crown of the head, its origin the crown (where the
/// body's `socket_head` is), to mount on `socket_head`.
fn helmet_rigid() -> Vec<u8> {
    let mut bin = Vec::new();
    let mut doc = json!({"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [], "meshes": [], "materials": [], "bufferViews": [], "accessors": []});
    let mesh = box_mesh(
        &mut doc,
        &mut bin,
        "helmet",
        ([-0.13, 1.74, -0.17], [0.13, 1.96, 0.08], [0.0, 1.8, -0.046]),
        (None, DARK),
    );
    doc["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "helmet", "mesh": mesh}));
    doc["buffers"] = json!([{"byteLength": bin.len()}]);
    pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// [`CONCEAL`]: a garment over the whole body that hides it ([`garment`]), with one box of
/// 2 mm bound to the head, which the viewer's own picture hides with the head.
fn conceal() -> Vec<u8> {
    garment(
        "conceal",
        &REGIONS,
        &[(
            "pin",
            [-0.001, 1.799, -0.001],
            [0.001, 1.801, 0.001],
            "head",
            DARK,
        )],
    )
}

/// The regions of the mannequin's body, as its file names their nodes.
const REGIONS: [&str; 16] = [
    "body_foot_l",
    "body_foot_r",
    "body_forearm_l",
    "body_forearm_r",
    "body_hand_l",
    "body_hand_r",
    "body_head",
    "body_neck",
    "body_pelvis",
    "body_shin_l",
    "body_shin_r",
    "body_thigh_l",
    "body_thigh_r",
    "body_torso",
    "body_upperarm_l",
    "body_upperarm_r",
];

/// A glove's size, metres in the mannequin's rest axes: 10 wide, 8 high, 14 deep over the
/// palm and the fingers of a hand (the first cut of these boxes was 14 x 16 x 20: no hand is
/// 16 cm thick).
const GLOVE_M: [f32; 3] = [0.10, 0.08, 0.14];

/// Gloves: a tan box over each hand, the size of [`GLOVE_M`], bound to `hand_r` and `hand_l`.
pub fn gloves() -> Vec<u8> {
    let [w, h, d] = GLOVE_M;
    let [x, y, z] = HAND_R_AT_REST;
    let [lo, hi] = [
        [x - w / 2.0, y - h / 2.0, z - d / 2.0],
        [x + w / 2.0, y + h / 2.0, z + d / 2.0],
    ];
    garment(
        "gloves",
        &[],
        &[
            ("glove_r", lo, hi, "hand_r", TAN),
            (
                "glove_l",
                [-hi[0], lo[1], lo[2]],
                [-lo[0], hi[1], hi[2]],
                "hand_l",
                TAN,
            ),
        ],
    )
}

/// Where the mannequin's right hand is at rest (the palm's centre, under the wrist joint),
/// metres in its own axes.
const HAND_R_AT_REST: [f32; 3] = [0.519, 1.055, -0.275];

pub fn worn(mesh: &str, id: &str, slot: &str, layer: u32, first_person: FirstPerson) -> Worn {
    let mut w = Worn::of(mesh);
    w.id = id.into();
    w.slot = slot.into();
    w.layer = layer;
    w.first_person = first_person;
    w
}

pub fn slot() -> WeaponSlot {
    WeaponSlot {
        name: "rifle".into(),
        launcher: Launcher::default(),
        model: Some(WEAPON.into()),
        held_socket: Some("hand_r".into()),
        stowed_socket: Some("back".into()),
        attachments: Vec::new(),
        switch_s: WeaponSlot::DEFAULT_SWITCH_S,
    }
}

/// A soldier at the origin facing -Z with the example weapon in its right hand, wearing
/// `wears`.
pub fn soldier(wears: Vec<Worn>) -> (World, gamecraft_world::HeightField, EntityId) {
    let (mut world, hf) = flat();
    let (sockets, held) = measured(&[
        (BODY, &read("examples/characters/mannequin.glb")),
        (WEAPON, &weapon()),
        (VEST, &vest(&[])),
        (HELMET_SKINNED, &helmet_skinned()),
        (CONCEAL, &conceal()),
    ]);
    world.set_model_sockets(sockets);
    world.set_model_holds(held);
    let mut components = vec![Component::Character(Character {
        eye_height_m: EYE[1],
        ..Character::default()
    })];
    let mut model = Model::of(BODY);
    model.wears = wears;
    components.push(Component::Model(model));
    components.push(Component::Weapons(Weapons {
        slots: vec![slot()],
        active: 0,
    }));
    let id = world
        .add_entity(EntityDraft {
            name: "Soldier".into(),
            components,
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf, id)
}

pub fn picture(r: &mut WorldRenderer, camera: Camera, time_s: f64) -> Picture {
    r.render(&PictureRequest {
        width: W,
        height: H,
        camera,
        time_s,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

/// The body of the soldier standing, aiming or not, its look `pitch_deg` up.
pub fn body(aiming: bool, pitch_deg: f32) -> BodyMotion {
    BodyMotion {
        upright: 1.0,
        head_pitch_deg: pitch_deg,
        aiming,
        ..BodyMotion::default()
    }
}

/// A view through the soldier's eyes: `pitch_deg` down is negative, as the window's is
/// (`gamecraft`'s `rig::first_person_at`, 70 degrees).
pub fn eyes(pitch_deg: f64, yaw_deg: f64) -> Camera {
    let (yaw, pitch) = (yaw_deg.to_radians(), pitch_deg.to_radians());
    let ahead = DVec3::new(
        -yaw.sin() * pitch.cos(),
        pitch.sin(),
        -yaw.cos() * pitch.cos(),
    );
    let eye = DVec3::from_array(EYE);
    Camera {
        position: EYE,
        target: (eye + ahead * 10.0).to_array(),
        fov_y_deg: 70.0,
    }
}

/// A view through the eyes of a soldier standing at `at`, `eye_height_m` over the base and
/// heading `yaw_deg` (0 looks down -z, 90 down -x): what the simulation reports as its eye.
pub fn eyes_at(at: [f64; 3], eye_height_m: f64, yaw_deg: f64) -> Camera {
    let yaw = yaw_deg.to_radians();
    let position = [at[0], at[1] + eye_height_m, at[2]];
    Camera {
        position,
        target: [
            position[0] - 10.0 * yaw.sin(),
            position[1],
            position[2] - 10.0 * yaw.cos(),
        ],
        fov_y_deg: 70.0,
    }
}

/// From the soldier's left side, three metres off, as `tests/weapon_pose.rs` looks at a soldier.
pub fn side() -> Camera {
    Camera {
        position: [-3.0, 1.1, 0.0],
        target: [0.0, 0.95, 0.0],
        fov_y_deg: 38.0,
    }
}

/// The renderer as the window sets it up in the first person, then the clock of the same
/// state run until the clips have faded in (1.2 s), then its picture.
pub fn first_person(
    r: &mut WorldRenderer,
    world: &World,
    hf: &gamecraft_world::HeightField,
    id: EntityId,
    held: Held,
    motion: BodyMotion,
    camera: Camera,
) -> Picture {
    r.set_followed_character(Some(id));
    r.set_hidden_character(Some(id));
    r.set_held(Some(held));
    r.set_bodies(BTreeMap::from([(id, motion)]));
    let problems = r.sync(world, Some(hf));
    // The mannequin has no prone clips of its own (said at every sync); nothing else is.
    let unsaid: Vec<String> = problems
        .iter()
        .filter(|p| !p.contains("no clip `prone_idle`") && !p.contains("no clip `crawl`"))
        .cloned()
        .collect();
    assert!(unsaid.is_empty(), "{unsaid:?}");
    // The clock runs without drawing (`WorldRenderer::advance`) until the clips have faded
    // in; the picture is the state at 1.2 s. Until 2026-12-07 seven pictures were drawn for
    // it, six thrown away: 18 s each on a hosted runner's software adapter.
    let mut t = 0.0;
    r.advance(camera, t).unwrap();
    for _ in 0..5 {
        t += 0.2;
        r.advance(camera, t).unwrap();
    }
    t += 0.2;
    picture(r, camera, t)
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

/// How many pixels of `p` in the rows `rows` (a share of the height) and the columns `cols`
/// (a share of the width) are within `tolerance` of `color`, and how many the window has.
pub fn near(
    p: &Picture,
    rows: (f32, f32),
    cols: (f32, f32),
    color: [u8; 3],
    tolerance: u8,
) -> (usize, usize) {
    let mut found = 0;
    let mut window = 0;
    for (row, line) in p
        .rgba
        .as_chunks::<4>()
        .0
        .chunks(p.width as usize)
        .enumerate()
    {
        let share = row as f32 / p.height as f32;
        if share < rows.0 || share >= rows.1 {
            continue;
        }
        for (col, px) in line.iter().enumerate() {
            let share = col as f32 / p.width as f32;
            if share < cols.0 || share >= cols.1 {
                continue;
            }
            window += 1;
            if (0..3).all(|k| px[k].abs_diff(color[k]) <= tolerance) {
                found += 1;
            }
        }
    }
    (found, window)
}

/// The hands of the hidden character: both on the weapon it was drawn with. A weapon a vault
/// lowers out of the view (`Held::lower`: it drops 20 cm and turns about the end of its
/// stock, since 2026-12-04) may leave the support hand a couple of centimetres short of the
/// handguard (`left_reached` is false under a centimetre): the weapon is out of the picture,
/// and the pose reaches as far as the arm goes.
pub fn check_hands(r: &WorldRenderer, id: EntityId, what: &str, lowered_by_a_vault: bool) {
    let held = r.hold_of(id).expect("the viewer's own pose is reported");
    println!("{what}: {:?}", held.report);
    assert!(held.report.supported, "{what}");
    assert!(held.report.right_miss_m < 0.02, "{what}: {:?}", held.report);
    assert!(held.report.left_miss_m < 0.02, "{what}: {:?}", held.report);
    assert!(
        held.report.left_reached || lowered_by_a_vault,
        "{what}: the support hand does not reach: {:?}",
        held.report
    );
}

/// What the viewer wears in the stills: the carrier and the gloves.
pub fn dressed() -> Vec<Worn> {
    vec![
        worn(VEST, "vest", "armour", 40, FirstPerson::Both),
        worn(GLOVES, "gloves", "hands", 10, FirstPerson::Both),
    ]
}

/// The point the held weapon is aimed on, in the world: where its frame was drawn
/// ([`WorldRenderer::held_frame`]) carries the sight its hold declares.
pub fn sight_point(r: &WorldRenderer, world: &World, camera: &Camera) -> (usize, usize) {
    let frame = r
        .held_frame()
        .expect("the weapon was drawn on the held frame");
    let sight = match world.model_held(WEAPON) {
        Some(held) => held.hold().sight_m,
        // Without a declared sight the view aims the default line
        // (`gamecraft_world::held::DEFAULT_SIGHT_M`).
        None => gamecraft_world::held::DEFAULT_SIGHT_M.map(f64::from),
    };
    let point = frame.transform_point3(DVec3::from_array(sight));
    let ndc = camera
        .project(point.to_array(), f64::from(W) / f64::from(H))
        .expect("the sight is in front of the camera");
    println!("the sight {point:?} is drawn at ndc {ndc:?}");
    (
        ((ndc[0] + 1.0) * 0.5 * f64::from(W)).round() as usize,
        ((1.0 - ndc[1]) * 0.5 * f64::from(H)).round() as usize,
    )
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Id {
    Body,
    Gear,
    Weapon,
    Other,
}

/// Which of the id colours a pixel of an id picture ([`Adapter::renderer_ids`]) shows, by
/// its hue: the picture's tone mapping darkens and mutes the colours (the body's magenta
/// comes out around (97, 64, 96), the gear's green around (38, 82, 25)), so each is known
/// by ratios: the body has red and blue a quarter over green and equal; the gear has green
/// a quarter over both (the grass is (120, 137, 83): not enough); the weapon has red double
/// its blue and well over its green (the sky has more blue than red). A blend of a body's
/// edge with the sky is not recognised under about three quarters of it: a sliver thinner
/// than that is not something a player sees.
fn id_of(px: [u8; 4]) -> Id {
    let (r, g, b) = (i32::from(px[0]), i32::from(px[1]), i32::from(px[2]));
    if r >= 36 && r * 4 >= g * 5 && b * 4 >= g * 5 && (r - b).abs() * 4 <= r.max(b) {
        Id::Body
    } else if g >= 40 && g * 4 >= r * 5 && g * 4 >= b * 5 {
        Id::Gear
    } else if r >= 60 && r * 5 >= g * 8 && r >= 2 * b {
        Id::Weapon
    } else {
        Id::Other
    }
}

/// How many pixels of an id picture are the body's and the gear's: what they cover, each
/// (a share of the frame is had by dividing by the pixels of the picture).
pub fn covered(p: &Picture) -> (usize, usize) {
    let mut body = 0;
    let mut gear = 0;
    for px in p.rgba.as_chunks::<4>().0 {
        match id_of(*px) {
            Id::Body => body += 1,
            Id::Gear => gear += 1,
            Id::Weapon | Id::Other => {}
        }
    }
    (body, gear)
}

/// How many pixels of `a` differ from `b` inside the square of half-width `half` round
/// (`cx`, `cy`), and how many the square has: what the body and the gear changed there,
/// against the same view without them.
pub fn differing_in(a: &Picture, b: &Picture, cx: usize, cy: usize, half: f64) -> (usize, usize) {
    let (w, h) = (a.width as usize, a.height as usize);
    let side = half.round() as i64;
    let (cx, cy) = (cx as i64, cy as i64);
    let mut found = 0;
    let mut window = 0;
    for y in (cy - side).max(0)..=(cy + side).min(h as i64 - 1) {
        for x in (cx - side).max(0)..=(cx + side).min(w as i64 - 1) {
            let i = (y * w as i64 + x) as usize * 4;
            window += 1;
            let (p, q) = (&a.rgba[i..i + 4], &b.rgba[i..i + 4]);
            if p.iter().zip(q).any(|(x, y)| x.abs_diff(*y) > 8) {
                found += 1;
            }
        }
    }
    (found, window)
}

/// What the pixels of an id picture inside the square of half-width `half` round (`cx`,
/// `cy`) show: how many of each id, and how many the square has.
pub fn ids_in(p: &Picture, cx: usize, cy: usize, half: f64) -> [usize; 5] {
    let (w, h) = (p.width as usize, p.height as usize);
    let side = half.round() as i64;
    let (cx, cy) = (cx as i64, cy as i64);
    let mut n = [0; 5];
    for y in (cy - side).max(0)..=(cy + side).min(h as i64 - 1) {
        for x in (cx - side).max(0)..=(cx + side).min(w as i64 - 1) {
            let i = (y * w as i64 + x) as usize * 4;
            n[match id_of(p.rgba[i..i + 4].try_into().unwrap()) {
                Id::Body => 0,
                Id::Gear => 1,
                Id::Weapon => 2,
                Id::Other => 3,
            }] += 1;
            n[4] += 1;
        }
    }
    n
}

/// The picture of the same view with the body, the gear and the weapon in id colours
/// ([`Adapter::renderer_ids`]).
pub fn id_picture(adapter: &Adapter, held: Held, motion: BodyMotion, camera: Camera) -> Picture {
    let mut r = adapter.renderer_ids();
    let (world, hf, id) = soldier(dressed());
    first_person(&mut r, &world, &hf, id, held, motion, camera)
}

/// The same view without the viewer's body: the weapon alone.
/// The same soldier in [`CONCEAL`]: the weapon alone is drawn in the first person, through
/// the pose the body gets with it (what the body and the gear add to the picture is the
/// difference).
fn soldier_with_a_concealed_body() -> (World, gamecraft_world::HeightField, EntityId) {
    soldier(vec![worn(CONCEAL, "conceal", "skin", 1, FirstPerson::Both)])
}

pub fn weapon_alone(adapter: &Adapter, held: Held, motion: BodyMotion, camera: Camera) -> Picture {
    let mut r = adapter.renderer();
    let (world, hf, id) = soldier_with_a_concealed_body();
    first_person(&mut r, &world, &hf, id, held, motion, camera)
}
