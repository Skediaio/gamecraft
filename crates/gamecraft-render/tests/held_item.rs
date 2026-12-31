//! The item a character with weapon slots holds is drawn (`docs/design/held-weapon.md`, *Which
//! weapon*; `docs/design/inventory.md`, *Weapons*): a rifleman with the example weapon
//! (`examples/models/example-weapon.glb`) as the item `rifle_a` in its `primary` slot and a
//! pistol (a box built here) as `pistol_a` in its `sidearm` slot, the slice 2 test material of
//! `gamecraft-engine/tests/it/weapon_kit.rs` given models. Through its eyes the rifle is held on
//! the frame, with the muzzle, of the same weapon mounted on a `launcher` character's hand; from
//! the side it is on the hand as that one's is. After the switch to the sidearm the pistol is
//! held, and with `held: null` nothing is. The items stay stowed in the world. The stills are
//! `out/held-evidence/{first,third}-person-{rifle,pistol}.png` at 1280x720. The GPU tests skip
//! without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_math::DMat4;
use gamecraft_project::MapSheet;
use gamecraft_render::held_item::HELD_SOCKET;
use gamecraft_render::map::CompassOnSheet;
use gamecraft_render::{
    Camera, Held, HeldViewFrame, MapFrame, Picture, PictureRequest, Transform, Values,
    WorldRenderer, card_deg_of, encode_png, headless_gpu,
};
use gamecraft_world::attachments::{Attachment, Socket};
use gamecraft_world::held::HeldModels;
use gamecraft_world::{
    Character, Component, Container, EntityDraft, EntityId, Model, Slot, Terrain, TerrainSource,
    World,
};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());
const BODY: &str = "models/body.glb";
const RIFLE: &str = "models/example-weapon.glb";
const PISTOL: &str = "models/pistol.glb";
const W: u32 = 1280;
const H: u32 = 720;
/// The eye of the character, level, looking north.
const EYE: [f64; 3] = [0.0, 1.65, 0.0];
/// How far two frames or muzzles may lie apart and still be the same, metres: the same
/// numbers through the same code, so nothing but rounding.
const SAME_M: f64 = 1e-9;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn out_dir() -> PathBuf {
    std::env::var_os("GAMECRAFT_OUT_DIR")
        .map_or_else(|| repo().join("out"), PathBuf::from)
        .join("held-evidence")
}

fn rifle() -> Vec<u8> {
    let path = repo().join("examples/models/example-weapon.glb");
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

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

/// A box of `size` (width, height, depth) standing on the origin, in `colour`, with the empty
/// nodes `sockets` (name, translation): a GLB.
fn boxed(size: [f64; 3], colour: [f64; 4], sockets: &[(&str, [f64; 3])]) -> Vec<u8> {
    let mut positions: Vec<[f32; 3]> = Vec::new();
    for axis in 0..3 {
        for sign in [0.0, 1.0] {
            let (a, b) = match axis {
                0 => (1, 2),
                1 => (2, 0),
                _ => (0, 1),
            };
            let corner = |u: f64, v: f64| {
                let mut p = [0.0; 3];
                p[axis] = (sign - 0.5) * size[axis];
                p[a] = (u - 0.5) * size[a];
                p[b] = (v - 0.5) * size[b];
                p[1] += size[1] * 0.5;
                p.map(|c| c as f32)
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
            positions.extend(quad);
        }
    }
    let mut bin = Vec::new();
    for p in &positions {
        for v in p {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let mut nodes = vec![json!({"name": "body", "mesh": 0})];
    for (name, at) in sockets {
        nodes.push(json!({"name": name, "translation": at}));
    }
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": (0..nodes.len()).collect::<Vec<_>>()}],
        "nodes": nodes,
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "material": 0}]}],
        "materials": [{"name": "paint", "pbrMetallicRoughness": {
            "baseColorFactor": colour, "metallicFactor": 0.0, "roughnessFactor": 0.9}}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": bin.len()}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": positions.len(),
                       "type": "VEC3",
                       "min": [-size[0] * 0.5, 0.0, -size[2] * 0.5],
                       "max": [size[0] * 0.5, size[1], size[2] * 0.5]}],
    });
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// A body 1.8 m tall with `socket_hand_r` 25 cm right, 1.3 m up and 30 cm ahead, level: left
/// out of every first-person picture of this test.
fn body() -> Vec<u8> {
    boxed(
        [0.5, 1.8, 0.3],
        [0.3, 0.32, 0.28, 1.0],
        &[("socket_hand_r", [0.25, 1.3, -0.3])],
    )
}

/// A pistol: a dark red box 4 cm wide, 13 cm tall and 20 cm long, its muzzle at the front.
fn pistol() -> Vec<u8> {
    boxed(
        [0.04, 0.13, 0.2],
        [0.6, 0.08, 0.05, 1.0],
        &[("socket_muzzle", [0.0, 0.1, -0.1])],
    )
}

/// A model file made on demand.
type File = (&'static str, fn() -> Vec<u8>);

const FILES: [File; 3] = [(BODY, body), (RIFLE, rifle), (PISTOL, pistol)];

type Sockets = BTreeMap<String, BTreeMap<String, Socket>>;

/// What the host measures of the models: their sockets and what the first person holds.
fn measured() -> (Sockets, HeldModels) {
    let (mut sockets, mut held) = (BTreeMap::new(), HeldModels::new());
    for (path, bytes) in FILES {
        let summary = gamecraft_project::inspect(&bytes(), &|_: &str| None).unwrap();
        assert!(
            summary.warnings().is_empty(),
            "{path}: {:?}",
            summary.warnings()
        );
        sockets.insert(path.to_string(), summary.sockets.clone());
        if !summary.held.is_empty() {
            held.insert(path.to_string(), summary.held);
        }
    }
    assert!(
        sockets[BODY].contains_key(HELD_SOCKET),
        "the hand is measured"
    );
    (sockets, held)
}

/// The launcher of `weapon_kit.rs`'s `launcher_c`.
fn launcher(muzzle_velocity_mps: f64, mode: &str) -> Component {
    serde_json::from_value(json!({"type": "launcher",
        "muzzle_velocity_mps": muzzle_velocity_mps, "dispersion_mrad": 0, "rate_s": 0.1,
        "reload_s": 1.0, "ballistic_coefficient": 200.0, "fire_modes": [mode]}))
    .unwrap()
}

fn component(value: serde_json::Value) -> Component {
    serde_json::from_value(value).unwrap()
}

/// A flat world in the afternoon, the models measured.
fn ground() -> (World, gamecraft_world::HeightField) {
    let mut world = World::new("kit", 1);
    let terrain = Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 14.0;
    world.environment.cloud_cover = 0.0;
    let (sockets, held) = measured();
    world.set_model_sockets(sockets);
    world.set_model_holds(held);
    (world, hf)
}

fn character() -> Component {
    Component::Character(Character {
        eye_height_m: EYE[1],
        ..Default::default()
    })
}

/// The rifleman of `weapon_kit.rs`: `rifle_a` on key 1, `pistol_a` on key 3, holding the
/// slot `held`.
fn kit(held: Option<&str>) -> (World, gamecraft_world::HeightField, EntityId) {
    let (mut world, hf) = ground();
    let weapon_slot = |name: &str, key: u8, tag: &str| Slot {
        weapon_key: Some(key),
        max_count: Some(1),
        accepts: serde_json::from_value(json!({"all": [tag]})).unwrap(),
        ..Slot::named(name)
    };
    let rifleman = world
        .add_entity(EntityDraft {
            name: "Rifleman".into(),
            components: vec![
                character(),
                Component::Model(Model::of(BODY)),
                Component::Container(Container {
                    held: held.map(str::to_string),
                    slots: vec![
                        weapon_slot("primary", 1, "weapon.long"),
                        weapon_slot("sidearm", 3, "weapon.short"),
                    ],
                    ..Container::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let well = |tag: &str| {
        component(json!({"type": "container", "slots": [
            {"name": "well", "accepts": {"all": [tag]}, "max_count": 1, "hidden": true}]}))
    };
    let rifle = world
        .add_entity(EntityDraft {
            name: "Rifle A".into(),
            position: [5.0, 0.0, 5.0],
            components: vec![
                component(json!({"type": "item", "mass_kg": 3.7, "volume_l": 4.5,
                    "tags": ["weapon", "weapon.long"],
                    "hold": {"draw_s": 1.2, "holster_s": 1.0}})),
                launcher(800.0, "auto"),
                well("mag.a"),
                Component::Model(Model::of(RIFLE)),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let pistol = world
        .add_entity(EntityDraft {
            name: "Pistol A".into(),
            position: [-5.0, 0.0, 5.0],
            components: vec![
                component(json!({"type": "item", "mass_kg": 0.9, "volume_l": 0.8,
                    "tags": ["weapon", "weapon.short"],
                    "hold": {"draw_s": 0.4, "holster_s": 0.3}})),
                launcher(360.0, "semi"),
                well("mag.p"),
                Component::Model(Model::of(PISTOL)),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    world.stow(rifle, rifleman, "primary").unwrap();
    world.stow(pistol, rifleman, "sidearm").unwrap();
    (world, hf, rifleman)
}

/// The same rifle as a plain `launcher` character's: the launcher on the character, the
/// example weapon mounted on its hand.
fn plain() -> (World, gamecraft_world::HeightField, EntityId) {
    let (mut world, hf) = ground();
    let id = world
        .add_entity(EntityDraft {
            name: "Rifleman".into(),
            components: vec![
                character(),
                launcher(800.0, "auto"),
                Component::Model(Model {
                    attachments: vec![Attachment::new(HELD_SOCKET, RIFLE)],
                    ..Model::of(BODY)
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf, id)
}

fn eyes() -> Camera {
    Camera {
        position: EYE,
        target: [EYE[0], EYE[1], EYE[2] - 10.0],
        fov_y_deg: 70.0,
    }
}

/// From the character's right and a little ahead, at the height of its hands.
fn side() -> Camera {
    Camera {
        position: [1.9, 1.5, -1.4],
        target: [0.1, 1.15, -0.2],
        fov_y_deg: 45.0,
    }
}

fn picture(r: &mut WorldRenderer, camera: Camera) -> Picture {
    r.render(&PictureRequest {
        width: W,
        height: H,
        camera,
        time_s: 0.0,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

fn save(name: &str, p: &Picture) {
    let dir = out_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

fn setup() -> Option<(MutexGuard<'static, ()>, WorldRenderer)> {
    let (guard, mut r) = renderer()?;
    r.resize(W, H);
    for (path, bytes) in FILES {
        r.provide_asset(path, bytes());
    }
    Some((guard, r))
}

/// Through the eyes of `id`, at the hip: the picture, the held frame and the muzzle.
fn first_person(
    r: &mut WorldRenderer,
    world: &World,
    hf: &gamecraft_world::HeightField,
    id: EntityId,
) -> (Picture, Option<DMat4>, Option<[f64; 3]>) {
    r.set_followed_character(Some(id));
    r.set_hidden_character(Some(id));
    r.set_held(Some(Held::settled(false)));
    let problems = r.sync(world, Some(hf));
    assert!(problems.is_empty(), "{problems:?}");
    let p = picture(r, eyes());
    (p, r.held_frame(), r.held_muzzle())
}

/// From the side, nobody's eyes.
fn third_person(
    r: &mut WorldRenderer,
    world: &World,
    hf: &gamecraft_world::HeightField,
) -> Picture {
    r.set_followed_character(None);
    r.set_hidden_character(None);
    r.set_held(None);
    let problems = r.sync(world, Some(hf));
    assert!(problems.is_empty(), "{problems:?}");
    picture(r, side())
}

/// The instances the scene draws of `asset` from `camera`.
fn instances(r: &WorldRenderer, camera: &Camera, asset: &str) -> usize {
    r.count_models(camera, f64::from(W) / f64::from(H))
        .iter()
        .filter(|m| m.asset == asset)
        .map(|m| m.instances)
        .sum()
}

fn far(a: DMat4, b: DMat4) -> f64 {
    a.to_cols_array()
        .iter()
        .zip(b.to_cols_array())
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f64::max)
}

fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f64::max)
}

#[test]
fn the_held_rifle_is_drawn_as_the_same_rifle_on_a_launcher_character() {
    let Some((_guard, mut r)) = setup() else {
        return;
    };
    let (world, hf, rifleman) = kit(Some("primary"));
    let (kit_fp, kit_frame, kit_muzzle) = first_person(&mut r, &world, &hf, rifleman);
    save("first-person-rifle.png", &kit_fp);
    let kit_frame = kit_frame.expect("the held rifle is drawn on the held frame");
    let kit_muzzle = kit_muzzle.expect("the held rifle has its muzzle");
    assert_eq!(instances(&r, &eyes(), RIFLE), 1, "one rifle is drawn");
    assert_eq!(instances(&r, &eyes(), PISTOL), 0, "the pistol stays stowed");
    let kit_side = third_person(&mut r, &world, &hf);
    save("third-person-rifle.png", &kit_side);
    // The world is the world: the items are still in their slots.
    let rifle = world.entities().find(|e| e.name == "Rifle A").unwrap().id;
    assert!(world.is_stowed(rifle));

    let (world, hf, id) = plain();
    let (plain_fp, plain_frame, plain_muzzle) = first_person(&mut r, &world, &hf, id);
    let plain_frame = plain_frame.unwrap();
    let plain_muzzle = plain_muzzle.unwrap();
    println!("held frame {kit_frame:?}, muzzle {kit_muzzle:?}");
    assert!(
        far(kit_frame, plain_frame) <= SAME_M,
        "the held frames differ: {kit_frame:?} against {plain_frame:?}"
    );
    assert!(
        apart(kit_muzzle, plain_muzzle) <= SAME_M,
        "the muzzles differ: {kit_muzzle:?} against {plain_muzzle:?}"
    );
    assert_eq!(
        kit_fp.rgba, plain_fp.rgba,
        "the first-person pictures differ"
    );
    let plain_side = third_person(&mut r, &world, &hf);
    assert_eq!(
        kit_side.rgba, plain_side.rgba,
        "the third-person pictures differ"
    );
}

#[test]
fn after_the_switch_the_pistol_is_held_and_with_empty_hands_nothing() {
    let Some((_guard, mut r)) = setup() else {
        return;
    };
    let (mut world, hf, rifleman) = kit(Some("primary"));
    let (_, rifle_frame, rifle_muzzle) = first_person(&mut r, &world, &hf, rifleman);
    assert!(rifle_frame.is_some());
    // The switch ends: the simulation moves `held` to the sidearm.
    world
        .entity_mut(rifleman)
        .unwrap()
        .container_mut()
        .unwrap()
        .held = Some("sidearm".into());
    let (pistol_fp, pistol_frame, pistol_muzzle) = first_person(&mut r, &world, &hf, rifleman);
    save("first-person-pistol.png", &pistol_fp);
    assert!(
        pistol_frame.is_some(),
        "the pistol is drawn on the held frame"
    );
    assert_eq!(instances(&r, &eyes(), PISTOL), 1, "the pistol is drawn");
    assert_eq!(instances(&r, &eyes(), RIFLE), 0, "the rifle is put away");
    assert!(
        apart(pistol_muzzle.unwrap(), rifle_muzzle.unwrap()) > 0.05,
        "the pistol's muzzle is not the rifle's"
    );
    let pistol_side = third_person(&mut r, &world, &hf);
    save("third-person-pistol.png", &pistol_side);
    assert_eq!(instances(&r, &side(), PISTOL), 1);
    // Empty hands: nothing is held, nothing of either is drawn.
    world
        .entity_mut(rifleman)
        .unwrap()
        .container_mut()
        .unwrap()
        .held = None;
    let (_, frame, muzzle) = first_person(&mut r, &world, &hf, rifleman);
    assert!(frame.is_none(), "nothing is held");
    assert!(muzzle.is_none());
    assert_eq!(instances(&r, &eyes(), PISTOL), 0);
    assert_eq!(instances(&r, &eyes(), RIFLE), 0);
}

// ---- an item's view of its own (`item.held_view`, 2026-12-31) ----

const BINOCULARS: &str = "models/binoculars.glb";
const OVERLAY: &str = "ui/binocular_reticle.png";
const CARD: &str = "ui/compass_card.png";
const DIGITS: &str = "ui/digits.png";
const SHEET: &str = "maps/sheet.png";
const RED: [u8; 4] = [220, 30, 30, 255];
const CARD_GREY: [u8; 4] = [235, 232, 220, 255];

/// Binoculars: a black box 12 cm wide, 5 cm tall and 12 cm deep, our own model.
fn binoculars() -> Vec<u8> {
    boxed([0.12, 0.05, 0.12], [0.05, 0.05, 0.06, 1.0], &[])
}

/// A PNG of `w` x `h` pixels: green everywhere but in a transparent circle of `radius` of the
/// height about the middle, with a black border of 2 pixels (our own overlay).
fn overlay_png(w: u32, h: u32) -> Vec<u8> {
    let mut px = vec![0u8; (w * h * 4) as usize];
    let (cx, cy, r) = (f64::from(w) * 0.5, f64::from(h) * 0.5, f64::from(h) * 0.35);
    for y in 0..h {
        for x in 0..w {
            let at = ((y * w + x) * 4) as usize;
            let (dx, dy) = (f64::from(x) + 0.5 - cx, f64::from(y) + 0.5 - cy);
            let inside = dx * dx + dy * dy <= r * r;
            let border = x < 2 || y < 2 || x >= w - 2 || y >= h - 2;
            px[at..at + 4].copy_from_slice(if border {
                &[0, 0, 0, 255]
            } else if inside {
                &[0, 0, 0, 0]
            } else {
                &[0, 170, 40, 255]
            });
        }
    }
    encode_png(&px, w, h).unwrap()
}

/// A PNG of a compass card 64 pixels wide: light grey with a red north mark across its top
/// tenth (our own image).
fn card_png() -> Vec<u8> {
    let side = 64u32;
    let mut px = vec![0u8; (side * side * 4) as usize];
    for y in 0..side {
        for x in 0..side {
            let dx = f64::from(x) + 0.5 - 32.0;
            let dy = f64::from(y) + 0.5 - 32.0;
            let at = ((y * side + x) * 4) as usize;
            if dx * dx + dy * dy > 32.0 * 32.0 {
                continue;
            }
            px[at..at + 4].copy_from_slice(if y < 6 { &RED } else { &CARD_GREY });
        }
    }
    encode_png(&px, side, side).unwrap()
}

/// A PNG of a bitmap font: ten cells in a row, each a flat grey 25 times its digit.
fn digits_png() -> Vec<u8> {
    let (w, h) = (100u32, 10u32);
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let grey = (x / 10) as u8 * 25;
            px[((y * w + x) * 4) as usize..][..4].copy_from_slice(&[grey, grey, grey, 255]);
        }
    }
    encode_png(&px, w, h).unwrap()
}

/// A sheet 200 x 150 pixels over a world 1000 m wide and 750 m deep, north up, a grid of
/// 200 m squares of six figures from the south-west corner; paper.
fn sheet() -> (Arc<MapSheet>, Vec<u8>) {
    let sheet = serde_json::from_value(json!({
        "name": "sheet", "image": SHEET,
        "world_to_image": {"a": [0, 750], "a_px": [0, 150], "b": [1000, 750], "b_px": [200, 150]},
        "grid": {"origin_m": [0, 750], "square_m": 200, "figures": 6}
    }))
    .unwrap();
    let (w, h) = (200u32, 150u32);
    let mut px = vec![0u8; (w * h * 4) as usize];
    for chunk in px.as_chunks_mut::<4>().0 {
        chunk.copy_from_slice(&[222, 210, 178, 255]);
    }
    (Arc::new(sheet), encode_png(&px, w, h).unwrap())
}

/// A character with a model and one weapon slot, `hands`, holding an item that declares
/// `view` on its component (`item.held_view`): the observer and the item, by id.
fn observer(view: serde_json::Value) -> (World, gamecraft_world::HeightField, EntityId, EntityId) {
    let (mut world, hf) = ground();
    let observer = world
        .add_entity(EntityDraft {
            name: "Observer".into(),
            components: vec![
                character(),
                Component::Model(Model::of(BODY)),
                Component::Container(Container {
                    held: Some("hands".into()),
                    slots: vec![Slot {
                        weapon_key: Some(1),
                        max_count: Some(1),
                        ..Slot::named("hands")
                    }],
                    ..Container::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let item = world
        .add_entity(EntityDraft {
            name: "Binoculars".into(),
            position: [5.0, 0.0, 5.0],
            components: vec![
                component(json!({"type": "item", "mass_kg": 0.65, "volume_l": 0.9,
                    "tags": ["optic"], "held_view": view})),
                Component::Model(Model::of(BINOCULARS)),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    world.stow(item, observer, "hands").unwrap();
    (world, hf, observer, item)
}

fn pixel(p: &Picture, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * p.width + x) * 4) as usize;
    p.rgba[at..at + 4].try_into().unwrap()
}

/// Whether the pixel's colour is `rgb`'s within `tolerance` (its alpha does not count).
fn is(p: [u8; 4], rgb: [u8; 4], tolerance: u8) -> bool {
    (0..3).all(|k| p[k].abs_diff(rgb[k]) <= tolerance)
}

/// How many pixels the two pictures differ in, by more than 40 on a channel.
fn changed(a: &Picture, b: &Picture) -> usize {
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(pa, pb)| (0..3).any(|k| pa[k].abs_diff(pb[k]) > 40))
        .count()
}

/// Binoculars taken in the hand from a weapon slot are raised through the view the item
/// declares (`item.held_view`), as a mount's view is: the one resolution finds it in the world,
/// the item is drawn in the hand, and the raised picture shows the overlay over the narrowed
/// field. The still is `out/held-evidence/first-person-binoculars-item.png`.
#[test]
fn an_item_in_the_hand_is_raised_through_the_view_it_declares() {
    let Some((_guard, mut r)) = setup() else {
        return;
    };
    r.provide_asset(BINOCULARS, binoculars());
    r.provide_asset(OVERLAY, overlay_png(W, H));
    let (world, hf, observer, item) = observer(json!({"fov_deg": 8.0, "overlay": OVERLAY}));
    // The one resolution, as the window and a picture use it: the item's own view.
    let view = gamecraft_render::held_item::view_of(&world, world.entity(observer).unwrap())
        .expect("the item declares a view");
    assert_eq!(view.field_of_view_deg(70.0), 8.0);
    assert_eq!(
        gamecraft_render::held_item::held_item(&world, world.entity(observer).unwrap())
            .unwrap()
            .mount()
            .held_view
            .as_ref()
            .map(|v| v.field_of_view_deg(70.0)),
        Some(8.0),
        "the mount carries it"
    );
    r.set_followed_character(Some(observer));
    r.set_hidden_character(Some(observer));
    r.set_held(Some(Held::settled(false)));
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    let plain = picture(&mut r, eyes());
    assert_eq!(
        instances(&r, &eyes(), BINOCULARS),
        1,
        "the item is drawn in the hand"
    );
    assert_eq!(instances(&r, &eyes(), RIFLE), 0);
    // Raised, as the window draws it: the field narrowed, the frame over the window.
    r.set_held_view(Some(HeldViewFrame {
        view: Arc::new(view.clone()),
        raise: 1.0,
        card_deg: 0.0,
        values: Values::of_yaw(0.0, EYE),
        place: Transform::window(f64::from(W), f64::from(H)),
        overlay: true,
    }));
    let raised = picture(
        &mut r,
        Camera {
            fov_y_deg: 8.0,
            ..eyes()
        },
    );
    save("first-person-binoculars-item.png", &raised);
    assert!(
        r.held_view_problem().is_none(),
        "{:?}",
        r.held_view_problem()
    );
    assert!(
        changed(&raised, &plain) > (W * H / 2) as usize,
        "the overlay is over the picture"
    );
    // The overlay's green beside the circle, the black border at the edge, the world in the circle.
    assert!(
        is(pixel(&raised, 40, 360), [0, 170, 40, 255], 12),
        "{:?}",
        pixel(&raised, 40, 360)
    );
    assert!(is(pixel(&raised, 1, 1), [0, 0, 0, 255], 6));
    assert!(!is(pixel(&raised, W / 2, H / 2), [0, 170, 40, 255], 40));
    r.set_held_view(None);
    assert_eq!(
        changed(&picture(&mut r, eyes()), &plain),
        0,
        "lowered: the picture as before"
    );
    // Nothing of this reached the world: the item is stowed, the holder has no mount.
    assert!(world.is_stowed(item));
    assert!(
        world
            .entity(observer)
            .unwrap()
            .model()
            .unwrap()
            .attachments
            .is_empty()
    );
}

/// The compass an item in the hand declares lies on the map as a mount's does: the window's
/// map frame takes the view from the item through the same resolution, and the card's north
/// mark is up where it was laid. The still is `out/held-evidence/map-compass-item.png`.
#[test]
fn the_compass_of_an_item_in_the_hand_lies_on_the_map() {
    let Some((_guard, mut r)) = setup() else {
        return;
    };
    r.provide_asset(BINOCULARS, binoculars());
    r.provide_asset(CARD, card_png());
    r.provide_asset(DIGITS, digits_png());
    let (sheet, png) = sheet();
    r.provide_asset(SHEET, png);
    let (mut world, hf, observer, _) = observer(json!({"zoom": 1,
        "needle": {"image": CARD, "centre": [0.5, 0.7], "radius": 0.4, "turns_with": "heading"},
        "font": {"image": DIGITS, "chars": "0123456789", "height": 0.05}}));
    let view = gamecraft_render::held_item::view_of(&world, world.entity(observer).unwrap())
        .expect("the item declares a view");
    assert!(view.needle.is_some() && view.font.is_some());
    // The frame the window builds (`Game::map_frame`): the compass of what the character
    // carries laid three quarters across the sheet and half way down.
    let mut frame = MapFrame::new(sheet);
    frame.cursor_px = None;
    frame.font = Some(Arc::new(view.font.clone().unwrap()));
    frame.compass = Some(CompassOnSheet {
        view: Arc::new(view.clone()),
        card_deg: card_deg_of(0.0),
        values: Values::of_yaw(0.0, [500.0, 0.0, 375.0]),
        at_m: [750.0, 375.0],
    });
    let size = [f64::from(W), f64::from(H)];
    let (laid, radius) = frame.compass_card_px(size, Some((200, 150))).unwrap();
    r.set_followed_character(None);
    r.set_hidden_character(None);
    r.set_held(None);
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    r.set_map(Some(frame));
    let map = picture(&mut r, eyes());
    save("map-compass-item.png", &map);
    assert!(r.map_problem().is_none(), "{:?}", r.map_problem());
    // Facing north: the card's red north mark is up, its grey body below the middle.
    let mark = pixel(
        &map,
        laid[0].round().clamp(0.0, f64::from(W - 1)) as u32,
        (laid[1] - radius * 0.85)
            .round()
            .clamp(0.0, f64::from(H - 1)) as u32,
    );
    assert!(is(mark, RED, 10), "the north mark up at {laid:?}: {mark:?}");
    let body = pixel(
        &map,
        laid[0].round().clamp(0.0, f64::from(W - 1)) as u32,
        (laid[1] + radius * 0.5)
            .round()
            .clamp(0.0, f64::from(H - 1)) as u32,
    );
    assert!(is(body, CARD_GREY, 10), "the card's body down: {body:?}");
    // Empty hands: nothing carried declares a view, and the map has no compass.
    world
        .entity_mut(observer)
        .unwrap()
        .container_mut()
        .unwrap()
        .held = None;
    assert!(
        gamecraft_render::held_item::view_of(&world, world.entity(observer).unwrap()).is_none(),
        "out of the hands, out of the picture"
    );
}
