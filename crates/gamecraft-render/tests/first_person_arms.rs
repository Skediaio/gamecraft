//! The first person: the viewer's own body, without its head, posed by the weapon it holds
//! (`docs/design/held-weapon.md`, *The body in the first person*; Salvo 47, 53 and 60). The
//! mannequin with the example weapon in its right hand, seen through its own eyes: both hands
//! are on the weapon, at the hip and aimed; looking down 60 degrees shows the chest and the
//! carrier as closed surfaces (no pixel of the ground where the body is), the head, a helmet
//! skinned to it and a rigid one on `socket_head` draw nothing; a character without a rig
//! shows the weapon alone as before. The third person's low-ready pictures are the base
//! commit's, byte for byte. The stills (1280x720) are written to `out/arms-evidence/` (or
//! `GAMECRAFT_OUT_DIR`). The tests skip without a GPU adapter and fail with
//! `GAMECRAFT_REQUIRE_GPU=1`.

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
        r.provide_asset(WEAPON, read("examples/models/example-weapon.glb"));
        r.provide_asset(VEST, vest(&[]));
        r.provide_asset(HELMET_SKINNED, helmet_skinned());
        r.provide_asset(HELMET_RIGID, helmet_rigid());
        r.provide_asset(GLOVES, gloves());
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

/// Gloves: a tan box over each hand, bound to `hand_r` and `hand_l`.
fn gloves() -> Vec<u8> {
    garment(
        "gloves",
        &[],
        &[
            (
                "glove_r",
                [0.468, 0.964, -0.382],
                [0.607, 1.127, -0.186],
                "hand_r",
                TAN,
            ),
            (
                "glove_l",
                [-0.607, 0.964, -0.382],
                [-0.468, 1.127, -0.186],
                "hand_l",
                TAN,
            ),
        ],
    )
}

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
        switch_s: WeaponSlot::DEFAULT_SWITCH_S,
    }
}

/// A soldier at the origin facing -Z with the example weapon in its right hand, wearing
/// `wears`.
fn soldier(wears: Vec<Worn>) -> (World, gamecraft_world::HeightField, EntityId) {
    let (mut world, hf) = flat();
    let body = read("examples/characters/mannequin.glb");
    world.set_model_sockets(sockets_of(&[
        (BODY, &body),
        (WEAPON, &read("examples/models/example-weapon.glb")),
        (VEST, &vest(&[])),
        (HELMET_SKINNED, &helmet_skinned()),
    ]));
    let mut model = Model::of(BODY);
    model.wears = wears;
    let id = world
        .add_entity(EntityDraft {
            name: "Soldier".into(),
            components: vec![
                Component::Character(Character {
                    eye_height_m: EYE[1],
                    ..Character::default()
                }),
                Component::Model(model),
                Component::Weapons(Weapons {
                    slots: vec![slot()],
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

/// The hands of the hidden character: both on the weapon it was drawn with.
fn check_hands(r: &WorldRenderer, id: EntityId, what: &str) {
    let held = r.hold_of(id).expect("the viewer's own pose is reported");
    println!("{what}: {:?}", held.report);
    assert!(held.report.supported, "{what}");
    assert!(held.report.right_miss_m < 0.02, "{what}: {:?}", held.report);
    assert!(
        held.report.left_reached && held.report.left_miss_m < 0.02,
        "{what}: {:?}",
        held.report
    );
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
    check_hands(&r, id, "looking down");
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
/// the look down at the chest; both hands on the weapon in each.
#[test]
fn the_first_person_stills() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mut r = adapter.renderer();
    let (world, hf, id) = soldier(vec![
        worn(VEST, "vest", "armour", 40, FirstPerson::Both),
        worn(GLOVES, "gloves", "hands", 10, FirstPerson::Both),
    ]);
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
        let p = first_person(
            &mut r,
            &world,
            &hf,
            id,
            held,
            body(held.aim > 0.5, 0.0),
            eyes(0.0, 0.0),
        );
        check_hands(&r, id, name);
        save(&format!("fp-rifle-{name}.png"), &p);
    }
    let p = first_person(
        &mut r,
        &world,
        &hf,
        id,
        Held::settled(true),
        body(true, -60.0),
        eyes(-60.0, 0.0),
    );
    check_hands(&r, id, "aimed, looking down");
    save("fp-rifle-aimed-look-down.png", &p);
}
