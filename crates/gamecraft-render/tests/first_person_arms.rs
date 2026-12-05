//! The first person: the viewer's own body, without its head, posed by the weapon it holds
//! (`docs/design/held-weapon.md`, *The body in the first person*). The
//! mannequin with the example weapon in its right hand, seen through its own eyes: both hands
//! are on the weapon, at the hip, on the way up and aimed; aimed, the body's right eye is the
//! camera and nothing of the body or the gear is in the window round the sight; looking down
//! 60 degrees shows the chest and the carrier as closed surfaces (no pixel of the ground
//! where the body is), the head, a helmet skinned to it and a rigid one on `socket_head` draw
//! nothing. The stills (1280x720) are written to `out/arms-evidence/` (or `GAMECRAFT_OUT_DIR`),
//! each beside a picture of the same view with the body, the gear and the weapon in id
//! colours. The tests
//! skip without a GPU adapter and fail with `GAMECRAFT_REQUIRE_GPU=1`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    clippy::type_complexity
)]

mod common;

use common::glb::box_mesh;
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

const BODY: &str = "characters/mannequin.glb";
const WEAPON: &str = "models/example-weapon.glb";
const VEST: &str = "gear/vest.glb";
const HELMET_SKINNED: &str = "gear/helmet-skinned.glb";
const HELMET_RIGID: &str = "gear/helmet-rigid.glb";
const GLOVES: &str = "gear/gloves.glb";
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
const SIGHT_WINDOW_PX: f64 = 32.0;
/// The most of the frame the viewer's own body and gear may cover at the hip and lowered,
/// as a share of the pixels: what a first person of a weapon carried low looks like in a
/// game one can play (the hands and the forearms from the lower corners, no more).
const COVER_MAX_SHARE: f64 = 0.20;
const W: u32 = 1280;
const H: u32 = 720;
/// The eye of the character, level, looking north (`-Z`): where a view through its eyes is
/// taken, as the simulation keeps it (`Character::default`).
const EYE: [f64; 3] = [0.0, 1.65, 0.0];

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> Vec<u8> {
    let path = repo().join(path);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn out_dir() -> PathBuf {
    std::env::var_os("GAMECRAFT_OUT_DIR")
        .map_or_else(|| repo().join("out/arms-evidence"), PathBuf::from)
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
    /// A renderer with the mannequin, the weapon and the gear of these tests provided.
    fn renderer(&self) -> WorldRenderer {
        let mut r = WorldRenderer::new(self.device.clone(), self.queue.clone());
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
    fn renderer_ids(&self) -> WorldRenderer {
        let mut r = WorldRenderer::new(self.device.clone(), self.queue.clone());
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

fn save(name: &str, p: &Picture) {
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
fn weapon() -> Vec<u8> {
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
fn measured(files: &[(&str, &[u8])]) -> (BTreeMap<String, BTreeMap<String, Socket>>, HeldModels) {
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
fn id_colours(bytes: &[u8], color: [f32; 3]) -> Vec<u8> {
    let (text, bin) = split_glb(bytes).unwrap();
    let mut doc: Value = serde_json::from_slice(text).unwrap();
    for m in doc["materials"].as_array_mut().unwrap() {
        m["pbrMetallicRoughness"]["baseColorFactor"] = json!([0.0, 0.0, 0.0, 1.0]);
        m["pbrMetallicRoughness"]["metallicFactor"] = json!(0.0);
        m["emissiveFactor"] = json!(color);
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

// ---------------------------------------------------------------- gear built in code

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

const OLIVE: [f32; 3] = [0.3, 0.35, 0.2];
const TAN: [f32; 3] = [0.75, 0.6, 0.4];
const DARK: [f32; 3] = [0.1, 0.1, 0.1];

/// A plate carrier: an olive box over the chest and the back, bound to `spine_03`.
fn vest(hides: &[&str]) -> Vec<u8> {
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
fn gloves() -> Vec<u8> {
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

fn worn(mesh: &str, id: &str, slot: &str, layer: u32, first_person: FirstPerson) -> Worn {
    let mut w = Worn::of(mesh);
    w.id = id.into();
    w.slot = slot.into();
    w.layer = layer;
    w.first_person = first_person;
    w
}

// ---------------------------------------------------------------- the scene

fn slot() -> WeaponSlot {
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
fn soldier(wears: Vec<Worn>) -> (World, gamecraft_world::HeightField, EntityId) {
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

fn picture(r: &mut WorldRenderer, camera: Camera, time_s: f64) -> Picture {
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
fn body(aiming: bool, pitch_deg: f32) -> BodyMotion {
    BodyMotion {
        upright: 1.0,
        head_pitch_deg: pitch_deg,
        aiming,
        ..BodyMotion::default()
    }
}

/// A view through the soldier's eyes: `pitch_deg` down is negative, as the window's is
/// (`gamecraft`'s `rig::first_person_at`, 70 degrees).
fn eyes(pitch_deg: f64, yaw_deg: f64) -> Camera {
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

/// From the soldier's left side, three metres off, as `tests/pose_gear.rs` looks at a soldier.
fn side() -> Camera {
    Camera {
        position: [-3.0, 1.1, 0.0],
        target: [0.0, 0.95, 0.0],
        fov_y_deg: 38.0,
    }
}

/// The renderer as the window sets it up in the first person, then pictures of the same state
/// until the clips have faded in: the last is the one kept.
fn first_person(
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
    let mut t = 0.0;
    let mut last = picture(r, camera, t);
    for _ in 0..6 {
        t += 0.2;
        last = picture(r, camera, t);
    }
    last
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

/// How many pixels of `p` in the rows `rows` (a share of the height) and the columns `cols`
/// (a share of the width) are within `tolerance` of `color`, and how many the window has.
fn near(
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
fn check_hands(r: &WorldRenderer, id: EntityId, what: &str, lowered_by_a_vault: bool) {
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
fn dressed() -> Vec<Worn> {
    vec![
        worn(VEST, "vest", "armour", 40, FirstPerson::Both),
        worn(GLOVES, "gloves", "hands", 10, FirstPerson::Both),
    ]
}

/// The point the held weapon is aimed on, in the world: where its frame was drawn
/// ([`WorldRenderer::held_frame`]) carries the sight its hold declares.
fn sight_point(r: &WorldRenderer, world: &World, camera: &Camera) -> (usize, usize) {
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
fn covered(p: &Picture) -> (usize, usize) {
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
fn differing_in(a: &Picture, b: &Picture, cx: usize, cy: usize, half: f64) -> (usize, usize) {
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
fn ids_in(p: &Picture, cx: usize, cy: usize, half: f64) -> [usize; 5] {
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
fn id_picture(adapter: &Adapter, held: Held, motion: BodyMotion, camera: Camera) -> Picture {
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

fn weapon_alone(adapter: &Adapter, held: Held, motion: BodyMotion, camera: Camera) -> Picture {
    let mut r = adapter.renderer();
    let (world, hf, id) = soldier_with_a_concealed_body();
    first_person(&mut r, &world, &hf, id, held, motion, camera)
}

// ---------------------------------------------------------------- tests

/// Looking down 60 degrees in the first person, the rifle at the hip: the chest and the
/// carrier are there as closed surfaces (not one pixel of the ground where the body is), and
/// the hands are on the weapon. The still is `fp-look-down.png`.
#[test]
fn looking_down_shows_the_chest_and_the_carrier() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mut r = adapter.renderer();
    let (world, hf, id) = soldier(vec![worn(VEST, "vest", "armour", 40, FirstPerson::Both)]);
    let p = first_person(
        &mut r,
        &world,
        &hf,
        id,
        Held::HIP,
        body(false, -60.0),
        eyes(-60.0, 0.0),
    );
    save("fp-look-down.png", &p);
    check_hands(&r, id, "looking down", false);
    // The ground, as this picture shows it where nothing stands: a corner of the sky-less
    // view (60 degrees down, 35 degrees of field: the top of the frame is still ground).
    let ground = [p.rgba[8 * 4], p.rgba[8 * 4 + 1], p.rgba[8 * 4 + 2]];
    println!("ground colour {ground:?}");
    // Where the chest is: the window over the middle of the frame is the body's.
    let (hole, window) = near(&p, (0.25, 0.55), (0.35, 0.65), ground, 10);
    assert_eq!(
        hole, 0,
        "{hole} of {window} pixels of the chest's window show the ground"
    );
    // The carrier is in the picture, and so is skin beside it (the arms, the shoulders).
    let carrier: [u8; 3] = OLIVE.map(|c| (c * 255.0) as u8);
    let (vest, _) = near(&p, (0.0, 1.0), (0.0, 1.0), carrier, 40);
    assert!(vest > 2000, "{vest} pixels of the carrier");
}

/// The body is single-sided as the engine reads it, so the viewer's own body never shows
/// the inside of its chest: its back faces are culled (the near plane of a view through a
/// character's eyes is [`gamecraft_render::NEAR_EYE_M`], 1 cm, so nothing of the body is cut
/// away to get that).
#[test]
fn the_body_is_drawn_with_its_back_faces_culled() {
    let data =
        gamecraft_render::model::parse(&read("examples/characters/mannequin.glb"), &|_: &str| None)
            .unwrap();
    assert!(
        !data.materials.iter().any(|m| m.double_sided),
        "the body's material draws both sides"
    );
    assert_eq!(gamecraft_render::NEAR_EYE_M, 0.01);
}

/// The head draws nothing in the first person: the picture is the same with the head's and
/// the neck's meshes hidden by a garment as without, and differs from the side (the same
/// garment hides them there).
#[test]
fn the_head_and_the_helmet_draw_nothing_in_the_first_person() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let aim = Held::settled(true);
    let look = body(true, 0.0);
    let camera = eyes(0.0, 0.0);
    // (a) The head and the neck themselves.
    let mut plain = adapter.renderer();
    let (world, hf, id) = soldier(vec![worn(VEST, "vest", "armour", 40, FirstPerson::Both)]);
    let a = first_person(&mut plain, &world, &hf, id, aim, look, camera);
    let mut r = adapter.renderer();
    r.provide_asset(VEST, vest(&["body_head", "body_neck"]));
    let (world, hf, id) = soldier(vec![worn(VEST, "vest", "armour", 40, FirstPerson::Both)]);
    let b = first_person(&mut r, &world, &hf, id, aim, look, camera);
    assert_eq!(
        differing_pixels(&a, &b),
        0,
        "the head changed the viewer's own picture"
    );
    drop(r);
    // (b) A helmet skinned to the head, worn in the first person too.
    let mut r = adapter.renderer();
    let (world, hf, id) = soldier(vec![
        worn(VEST, "vest", "armour", 40, FirstPerson::Both),
        worn(HELMET_SKINNED, "helmet", "helmet", 50, FirstPerson::Both),
    ]);
    let c = first_person(&mut r, &world, &hf, id, aim, look, camera);
    assert_eq!(
        differing_pixels(&a, &c),
        0,
        "a helmet on the head changed the viewer's own picture"
    );
    drop(r);
    // (c) A rigid helmet on `socket_head`, worn in the first person too.
    let mut rigid = Worn::of(HELMET_RIGID);
    rigid.id = "helmet".into();
    rigid.slot = "helmet".into();
    rigid.layer = 50;
    rigid.mount = "socket_head".into();
    let mut r = adapter.renderer();
    let (world, hf, id) = soldier(vec![
        worn(VEST, "vest", "armour", 40, FirstPerson::Both),
        rigid.clone(),
    ]);
    let d = first_person(&mut r, &world, &hf, id, aim, look, camera);
    assert_eq!(
        differing_pixels(&a, &d),
        0,
        "a rigid helmet changed the viewer's own picture"
    );
    drop(r);
    // From the side the same helmet is drawn, and the hidden head is not: the garment's
    // `hides` does what it says where the head is seen.
    let mut bare = adapter.renderer();
    let (world, hf, _id) = soldier(vec![
        worn(VEST, "vest", "armour", 40, FirstPerson::Both),
        rigid,
    ]);
    let _ = bare.sync(&world, Some(&hf));
    let with = picture(&mut bare, side(), 0.0);
    let (world, hf, _id) = soldier(vec![worn(VEST, "vest", "armour", 40, FirstPerson::Both)]);
    let _ = bare.sync(&world, Some(&hf));
    let without = picture(&mut bare, side(), 0.0);
    assert!(
        differing_pixels(&with, &without) > 500,
        "the helmet is drawn from the side"
    );
}

/// The stills, 1280x720: the rifle at the hip, aimed, lowered (a vault), with gloves, and
/// the look down at the chest; both hands on the weapon in each (lowered by a vault, the
/// support hand within 2 cm: the weapon is out of the view). Aimed, the eye the renderer
/// reports for the body is the camera. Each still has its id picture beside it
/// (`fp-id-rifle-*.png`): the body magenta, the gear green, the weapon orange.
#[test]
fn the_first_person_stills() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mut r = adapter.renderer();
    let (world, hf, id) = soldier(dressed());
    let mut stills: Vec<(&str, Held, BodyMotion, Camera)> = Vec::new();
    for (name, held) in [
        ("hip", Held::HIP),
        ("aimed", Held::settled(true)),
        (
            "lowered",
            Held {
                lower: 1.0,
                ..Held::HIP
            },
        ),
    ] {
        stills.push((name, held, body(held.aim > 0.5, 0.0), eyes(0.0, 0.0)));
    }
    stills.push((
        "aimed-look-down",
        Held::settled(true),
        body(true, -60.0),
        eyes(-60.0, 0.0),
    ));
    stills.push(("look-down", Held::HIP, body(false, -60.0), eyes(-60.0, 0.0)));
    for (name, held, motion, camera) in &stills {
        let p = first_person(&mut r, &world, &hf, id, *held, *motion, *camera);
        check_hands(&r, id, name, held.lower > 0.5);
        let still = if *name == "look-down" {
            "fp-look-down.png".to_string()
        } else {
            format!("fp-rifle-{name}.png")
        };
        save(&still, &p);
        if held.aim > 0.5 {
            // The eye of the body as it was drawn is the camera ([`WorldRenderer::hold_of`]).
            let eye = r.hold_of(id).unwrap().report.eye;
            let off = (DVec3::from(eye) - DVec3::from(camera.position)).length();
            let report = r.hold_of(id).unwrap().report;
            println!(
                "{name}: the body's right eye as drawn {eye:?}, {off:.4} m from the camera; the body moved {:.3} m for it, the butt {:.3} m from the pocket",
                report.eye_shift_m,
                report.butt_miss_m.unwrap_or(0.0)
            );
            assert!(
                off < 0.002,
                "{name}: the right eye is {off:.3} m from the camera"
            );
        }
        let q = id_picture(&adapter, *held, *motion, *camera);
        let (body_px, gear_px) = covered(&q);
        let all = f64::from(q.width * q.height);
        println!(
            "{name}: the body covers {:.1} % of the frame, the gear {:.1} %, together {:.1} %",
            100.0 * body_px as f64 / all,
            100.0 * gear_px as f64 / all,
            100.0 * (body_px + gear_px) as f64 / all
        );
        save(&still.replace("fp-", "fp-id-"), &q);
    }
}

/// Aimed, nothing of the viewer's own body or gear is between the eye and the sight: in the
/// square of [`SIGHT_WINDOW_PX`] round the point the weapon's sight is drawn on (the middle
/// of the view), every pixel of the id picture is the weapon's or the world's, none the
/// body's or the gear's. How many pixels of the square differ from the picture of the same
/// soldier in [`CONCEAL`] (the weapon alone) is printed beside it: what the body and the
/// gear change there, shadows included. Elsewhere the body is drawn (it is what the hands on
/// the weapon are). With the weapon on the default sight line instead ([`weapon`] without its
/// declared sight) the window holds the hand on the grip, before and after the body was moved
/// onto the camera: that line, not the body, is what blocked the sight.
#[test]
fn aimed_nothing_of_the_body_is_between_the_eye_and_the_sight() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let aim = Held::settled(true);
    let look = body(true, 0.0);
    let camera = eyes(0.0, 0.0);
    let mut with = adapter.renderer();
    let (world, hf, id) = soldier(dressed());
    let a = first_person(&mut with, &world, &hf, id, aim, look, camera);
    check_hands(&with, id, "aimed", false);
    let (cx, cy) = sight_point(&with, &world, &camera);
    assert!(
        (cx as f64 - f64::from(W) / 2.0).abs() <= 1.0
            && (cy as f64 - f64::from(H) / 2.0).abs() <= 1.0,
        "a settled aim draws the sight at the middle of the view, not ({cx}, {cy})"
    );
    let alone = weapon_alone(&adapter, aim, look, camera);
    save("fp-rifle-aimed-weapon-alone.png", &alone);
    let (changed, window) = differing_in(&a, &alone, cx, cy, SIGHT_WINDOW_PX);
    println!(
        "{changed} of {window} pixels within {SIGHT_WINDOW_PX} px of the sight differ from the picture without the body"
    );
    assert!(
        differing_pixels(&a, &alone) > 1000,
        "the viewer's body is not in the picture"
    );
    let q = id_picture(&adapter, aim, look, camera);
    save("fp-id-rifle-aimed.png", &q);
    let [body_px, gear_px, weapon_px, world_px, id_window] = ids_in(&q, cx, cy, SIGHT_WINDOW_PX);
    println!(
        "within {SIGHT_WINDOW_PX} px of the sight: {body_px} body, {gear_px} gear, {weapon_px} weapon, {world_px} world, of {id_window} pixels"
    );
    assert!(
        weapon_px > 0,
        "the weapon is not in the window round its own sight"
    );
    assert_eq!(
        body_px + gear_px,
        0,
        "{body_px} body and {gear_px} gear pixels within {SIGHT_WINDOW_PX} px of the sight"
    );
    // The same in the wider window, for the record (the support hand on the handguard).
    let wide = ids_in(&q, cx, cy, 2.0 * SIGHT_WINDOW_PX);
    println!(
        "within {} px: {} body, {} gear, {} weapon, {} world, of {}",
        2.0 * SIGHT_WINDOW_PX,
        wide[0],
        wide[1],
        wide[2],
        wide[3],
        wide[4]
    );
}

/// At the hip and lowered (a vault) the body and the gear together cover less than
/// [`COVER_MAX_SHARE`] of the frame: a first person a player can play. Measured on the id
/// pictures; printed for the aimed picture too.
#[test]
fn at_the_hip_and_lowered_the_body_and_the_gear_cover_less_than_a_share_of_the_frame() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let lowered = Held {
        lower: 1.0,
        ..Held::HIP
    };
    for (name, held, motion, camera) in [
        ("hip", Held::HIP, body(false, 0.0), eyes(0.0, 0.0)),
        ("lowered", lowered, body(false, 0.0), eyes(0.0, 0.0)),
        (
            "aimed",
            Held::settled(true),
            body(true, 0.0),
            eyes(0.0, 0.0),
        ),
    ] {
        let q = id_picture(&adapter, held, motion, camera);
        let (body_px, gear_px) = covered(&q);
        let all = f64::from(q.width * q.height);
        let share = (body_px + gear_px) as f64 / all;
        println!(
            "{name}: the body {:.2} %, the gear {:.2} %, together {:.2} % of the frame",
            100.0 * body_px as f64 / all,
            100.0 * gear_px as f64 / all,
            100.0 * share
        );
        assert!(
            share < COVER_MAX_SHARE,
            "{name}: the body and the gear cover {:.1} % of the frame",
            100.0 * share
        );
    }
}
