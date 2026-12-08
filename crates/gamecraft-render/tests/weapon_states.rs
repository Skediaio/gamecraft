//! The weapon's states in the picture (`docs/design/held-weapon.md`, *A visible reload*): a
//! soldier holds a weapon and reloads it, and the picture shows it in the third person and in
//! the first, at five times through the reload: the weapon tilted, the support hand at the
//! magazine well, the magazine out and away at the pouch, back and seated, and, for a weapon
//! that ran empty, the charging handle pulled. The example weapon plays its own clips for it
//! (`reload`, `reload_empty`), fitted to the reload's time; a weapon of boxes without a clip
//! plays the sequence by hand, its magazine and its charging handle moved. The phase comes
//! from the simulation ([`gamecraft_sim::Sim::reload_of`]), as the window hands it over. The
//! stills are `out/wstates-evidence/reload-{third,first}-{clip,hand}-{0..4}.png` at 1280x720.
//! The tests skip without a GPU adapter and fail with `GAMECRAFT_REQUIRE_GPU=1`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::held::Held;
use gamecraft_render::reload::{self, ReloadPose};
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_sim::{Input, Sim};
use gamecraft_world::attachments::Socket;
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Launcher, Model, Terrain, TerrainSource,
    WeaponSlot, World,
};
use glam::{DMat4, DVec3};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());
/// The models' asset names, and the files they are read from.
const BODY: &str = "characters/mannequin.glb";
const BODY_FILE: &str = "examples/characters/mannequin.glb";
const WEAPON: &str = "models/example-weapon.glb";
const WEAPON_FILE: &str = "examples/models/example-weapon.glb";
const BOXES: &str = "models/box-weapon.glb";
const W: u32 = 1280;
const H: u32 = 720;
/// The eye of the character, level, looking north.
const EYE: [f64; 3] = [0.0, 1.65, 0.0];
/// The five times through a reload, as its phase.
const TIMES: [f64; 5] = [0.08, 0.22, 0.36, 0.5, 0.86];

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> Vec<u8> {
    let path = repo().join(path);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn out_dir() -> PathBuf {
    std::env::var_os("GAMECRAFT_OUT_DIR")
        .map_or_else(|| repo().join("out"), PathBuf::from)
        .join("wstates-evidence")
}

fn gpu() -> Option<(MutexGuard<'static, ()>, WorldRenderer)> {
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

fn save(name: &str, p: &Picture) {
    let dir = out_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

// A weapon of boxes, for a reload played by hand: a receiver, a magazine under it and a
// charging handle on its left, the sockets the hold and the reload need, and no clip.

/// The triangles of a box standing on a node's origin: `size` (width, height, depth), its
/// bottom face at the origin.
fn box_positions(size: [f64; 3]) -> Vec<[f32; 3]> {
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
    positions
}

/// A GLB of boxes, each at a node: (name, size, colour, translation), and the sockets, empty
/// nodes: (name, translation, rotation `[x, y, z, w]`).
type Boxed = (&'static str, [f64; 3], [f64; 4], [f64; 3]);
type Plugged = (&'static str, [f64; 3], [f64; 4]);

fn boxes_glb(parts: &[Boxed], sockets: &[Plugged]) -> Vec<u8> {
    let mut bin = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let mut materials = Vec::new();
    let mut meshes = Vec::new();
    let mut nodes = Vec::new();
    for (i, (_, size, colour, at)) in parts.iter().enumerate() {
        let positions = box_positions(*size);
        let offset = bin.len();
        for p in &positions {
            for v in p {
                bin.extend_from_slice(&v.to_le_bytes());
            }
        }
        views.push(json!({"buffer": 0, "byteOffset": offset, "byteLength": bin.len() - offset}));
        accessors.push(json!({
            "bufferView": i, "componentType": 5126, "count": positions.len(), "type": "VEC3",
            "min": [-size[0] * 0.5, 0.0, -size[2] * 0.5],
            "max": [size[0] * 0.5, size[1], size[2] * 0.5],
        }));
        materials.push(
            json!({"name": format!("paint{i}"), "pbrMetallicRoughness": {
            "baseColorFactor": colour, "metallicFactor": 0.1, "roughnessFactor": 0.8}}),
        );
        meshes.push(json!({"primitives": [{"attributes": {"POSITION": i}, "material": i}]}));
        nodes.push(json!({"name": parts[i].0, "mesh": i, "translation": at}));
    }
    for (name, at, rotation) in sockets {
        nodes.push(json!({"name": name, "translation": at, "rotation": rotation}));
    }
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": (0..nodes.len()).collect::<Vec<_>>()}],
        "nodes": nodes,
        "meshes": meshes,
        "materials": materials,
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": views,
        "accessors": accessors,
    });
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// A rifle of boxes in the example weapon's measures: the grip at `socket_grip_r`, the
/// handguard socket turned as the example's, the magazine's top at the well, the charging
/// handle on the left; no clip at all.
fn box_weapon() -> Vec<u8> {
    boxes_glb(
        &[
            (
                "receiver",
                [0.04, 0.06, 0.40],
                [0.15, 0.16, 0.17, 1.0],
                [0.0, 0.09, -0.05],
            ),
            (
                "magazine",
                [0.03, 0.20, 0.05],
                [0.35, 0.12, 0.08, 1.0],
                [0.0, -0.11, -0.08],
            ),
            (
                "charging_handle",
                [0.03, 0.02, 0.04],
                [0.5, 0.5, 0.5, 1.0],
                [-0.045, 0.12, -0.06],
            ),
            (
                "grip",
                [0.03, 0.09, 0.05],
                [0.1, 0.1, 0.1, 1.0],
                [0.0, -0.04, 0.045],
            ),
        ],
        &[
            ("socket_grip_r", [0.0, 0.05, 0.045], [0.0, 0.0, 0.0, 1.0]),
            (
                "socket_handguard",
                [0.0, 0.09, -0.25],
                [-0.5, -0.5, 0.5, 0.5],
            ),
            (
                "socket_magazine_well",
                [0.0, 0.09, -0.08],
                [0.0, 0.0, 0.0, 1.0],
            ),
            (
                "socket_charging_handle",
                [-0.03, 0.13, -0.04],
                [0.0, 0.0, 0.0, 1.0],
            ),
            ("socket_sight", [0.0, 0.17, 0.05], [0.0, 0.0, 0.0, 1.0]),
            ("socket_muzzle", [0.0, 0.12, -0.25], [0.0, 0.0, 0.0, 1.0]),
        ],
    )
}

fn measured(files: &[(&str, &[u8])]) -> BTreeMap<String, BTreeMap<String, Socket>> {
    files
        .iter()
        .map(|(asset, bytes)| {
            let summary = gamecraft_project::inspect(bytes, &|_: &str| None).unwrap();
            assert!(
                summary.warnings().is_empty(),
                "{asset}: {:?}",
                summary.warnings()
            );
            (asset.to_string(), summary.sockets.clone())
        })
        .collect()
}

/// A flat world in the afternoon.
fn flat() -> (World, gamecraft_world::HeightField) {
    let mut world = World::new("states", 1);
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

/// A launcher of three rounds, one every 0.1 s, reloaded in 2 s (3 s empty).
fn launcher() -> Launcher {
    Launcher {
        muzzle_velocity_mps: 800.0,
        mass_kg: 0.0109,
        ballistic_coefficient: 200.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 3,
        reload_s: 2.0,
        reload_empty_s: Some(3.0),
        max_flight_s: 2.0,
        ..Default::default()
    }
}

/// A soldier at the origin facing -Z with the example weapon on its right hand, as a slot's
/// model (`design/held-weapon.md`, *Carried in slots*), holding `active`.
fn soldier(active: usize, weapons: &[&str]) -> (World, gamecraft_world::HeightField, EntityId) {
    let (mut world, hf) = flat();
    let mut sockets = measured(&[(BODY, &read(BODY_FILE))]);
    for weapon in weapons {
        let bytes = if *weapon == BOXES {
            box_weapon()
        } else {
            read(WEAPON_FILE)
        };
        for (asset, measured_sockets) in measured(&[(weapon, &bytes)]) {
            sockets.insert(asset, measured_sockets);
        }
    }
    world.set_model_sockets(sockets);
    let slots = weapons
        .iter()
        .enumerate()
        .map(|(index, weapon)| WeaponSlot {
            name: format!("slot{index}"),
            launcher: launcher(),
            model: Some((*weapon).to_owned()),
            held_socket: Some("hand_r".into()),
            stowed_socket: Some("back".into()),
            attachments: Vec::new(),
            switch_s: WeaponSlot::DEFAULT_SWITCH_S,
        })
        .collect();
    let id = world
        .add_entity(EntityDraft {
            name: "Soldier".into(),
            components: vec![
                Component::Character(Character {
                    eye_height_m: EYE[1],
                    ..Default::default()
                }),
                Component::Model(Model::of(BODY)),
                Component::Weapons(gamecraft_world::Weapons { slots, active }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf, id)
}

/// From the character's right and a little ahead, at the height of its hands.
fn side() -> Camera {
    Camera {
        position: [1.3, 1.55, -0.9],
        target: [0.1, 1.2, -0.2],
        fov_y_deg: 45.0,
    }
}

/// From behind the character's right shoulder, above, looking down at its hands: where the
/// third person's player looks at a reload.
fn over() -> Camera {
    Camera {
        position: [0.9, 2.0, 0.9],
        target: [0.0, 1.2, -0.25],
        fov_y_deg: 45.0,
    }
}

/// From the front-left, to see the well, the magazine and the support hand.
fn front() -> Camera {
    Camera {
        position: [-1.1, 1.5, -1.5],
        target: [0.0, 1.15, -0.2],
        fov_y_deg: 45.0,
    }
}

fn eyes() -> Camera {
    Camera {
        position: EYE,
        target: [EYE[0], EYE[1], EYE[2] - 10.0],
        fov_y_deg: 70.0,
    }
}

/// Syncs the scene, refusing every problem but the mannequin's two known ones (it has no
/// prone clips: the stance pose plays, still).
fn sync(r: &mut WorldRenderer, world: &World, hf: &gamecraft_world::HeightField) {
    let problems: Vec<String> = r
        .sync(world, Some(hf))
        .into_iter()
        .filter(|p| {
            !p.contains("the file has no clip `prone_idle`")
                && !p.contains("the file has no clip `crawl`")
        })
        .collect();
    assert!(problems.is_empty(), "{problems:?}");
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

/// The third person, the soldier reloading at `done`: the picture and the weapon's frame in
/// the world.
fn third_person(
    r: &mut WorldRenderer,
    world: &World,
    hf: &gamecraft_world::HeightField,
    id: EntityId,
    done: f64,
    empty: bool,
    camera: Camera,
) -> (Picture, DMat4) {
    reloading_third_person(r, world, hf, id, done, empty);
    let p = picture(r, camera);
    // The soldier stands at the origin facing -Z: the body's axes are the world's.
    let held = r.hold_of(id).expect("the soldier holds its weapon");
    (p, held.weapon.as_dmat4())
}

/// [`third_person`] without the picture: the weapon's frame where the body poses for it at
/// `done` of the reload, with nothing drawn (`WorldRenderer::advance`). Until 2026-12-07 a
/// picture of 1280 x 720 was drawn for the frame alone and thrown away.
fn third_person_frame(
    r: &mut WorldRenderer,
    world: &World,
    hf: &gamecraft_world::HeightField,
    id: EntityId,
    done: f64,
    empty: bool,
) -> DMat4 {
    reloading_third_person(r, world, hf, id, done, empty);
    r.advance(side(), 0.0).unwrap();
    r.hold_of(id)
        .expect("the soldier holds its weapon")
        .weapon
        .as_dmat4()
}

/// Nobody's eyes and no weapon held in the first person: the soldier of `id` reloading at
/// `done`, in the scene.
fn reloading_third_person(
    r: &mut WorldRenderer,
    world: &World,
    hf: &gamecraft_world::HeightField,
    id: EntityId,
    done: f64,
    empty: bool,
) {
    r.set_followed_character(None);
    r.set_hidden_character(None);
    r.set_held(None);
    r.set_reloads(BTreeMap::from([(
        id,
        ReloadPose {
            done,
            empty,
            total_s: if empty { 3.0 } else { 2.0 },
        },
    )]));
    sync(r, world, hf);
}

/// Through the soldier's eyes, its weapon reloading at `done`.
fn first_person(
    r: &mut WorldRenderer,
    world: &World,
    hf: &gamecraft_world::HeightField,
    id: EntityId,
    done: f64,
    empty: bool,
) -> Picture {
    r.set_followed_character(Some(id));
    r.set_hidden_character(Some(id));
    r.set_held(Some(Held::settled(false).reloading(Some(done))));
    r.set_reloads(BTreeMap::from([(
        id,
        ReloadPose {
            done,
            empty,
            total_s: if empty { 3.0 } else { 2.0 },
        },
    )]));
    sync(r, world, hf);
    picture(r, eyes())
}

/// The phase the simulation gives after `ticks` of a reload started by the last round, and
/// what it says of it: that the picture is driven by the same numbers.
#[test]
fn the_phase_is_the_simulation_s() {
    let mut w = World::new("phase", 1);
    w.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let id = w
        .add_entity(EntityDraft {
            name: "Rifleman".into(),
            components: vec![
                Component::Character(Character::default()),
                Component::Launcher(launcher()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(w).unwrap();
    sim.set_input(
        id,
        Input {
            fire: true,
            ..Input::default()
        },
    )
    .unwrap();
    let mut phases = Vec::new();
    for _ in 0..260 {
        sim.step(1);
        let _ = sim.take_events();
        if let Some(reload) = sim.reload_of(id) {
            // A plain launcher emptied by its last round reloads over `reload_empty_s` (3 s),
            // chamber and magazine together (`Sim::reload_of`).
            assert!(reload.empty && reload.total_s == 3.0, "{reload:?}");
            phases.push(reload.done);
        } else if !phases.is_empty() {
            break;
        }
    }
    assert_eq!(phases.len(), 180, "3 s of 60 ticks");
    assert!(
        (phases[0] - 0.0).abs() < 1e-9 && (phases[179] - 179.0 / 180.0).abs() < 1e-9,
        "{:?}",
        &phases[..2]
    );
}

/// Five times through a reload of the example weapon, which plays its own clips: from the
/// side and through the soldier's eyes. The weapon is tilted meanwhile and the support hand
/// is off the handguard; the clips' magazine is out of the well at the swap.
#[test]
fn the_reload_shows_in_both_persons_from_the_weapon_s_clips() {
    let Some((_guard, mut r)) = gpu() else {
        return;
    };
    r.resize(W, H);
    r.provide_asset(BODY, read(BODY_FILE));
    r.provide_asset(WEAPON, read(WEAPON_FILE));
    let (world, hf, id) = soldier(0, &[WEAPON]);
    for (n, done) in TIMES.into_iter().enumerate() {
        let empty = n == 4;
        let (p, weapon) = third_person(&mut r, &world, &hf, id, done, empty, over());
        save(&format!("reload-third-clip-{n}.png"), &p);
        let (p, _) = third_person(&mut r, &world, &hf, id, done, empty, side());
        save(&format!("reload-third-clip-side-{n}.png"), &p);
        // Tilted: the bore is off the level hold's (the level hold is where the body poses
        // for the weapon; no picture is needed for that).
        let level = third_person_frame(&mut r, &world, &hf, id, 1.0, false);
        let bore = |w: DMat4| w.transform_vector3(DVec3::NEG_Z).normalize();
        let angle = bore(weapon)
            .dot(bore(level))
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees();
        assert!(
            (20.0..65.0).contains(&angle),
            "at {done} the bore is off by {angle} degrees"
        );
        // Nothing moved by hand: the clips play.
        assert!(r.reload_offsets().is_empty(), "{:?}", r.reload_offsets());
        let p = first_person(&mut r, &world, &hf, id, done, empty);
        save(&format!("reload-first-clip-{n}.png"), &p);
    }
}

/// Five times through a reload of a weapon without a clip, played by hand: the magazine part
/// is away from the well during the swap and back at the end, the charging handle is pulled
/// for a weapon that ran empty, and the support hand is where the reload has it.
#[test]
fn a_weapon_without_a_clip_reloads_by_hand() {
    let Some((_guard, mut r)) = gpu() else {
        return;
    };
    r.resize(W, H);
    r.provide_asset(BODY, read(BODY_FILE));
    r.provide_asset(BOXES, box_weapon());
    let (world, hf, id) = soldier(0, &[BOXES]);
    // The well, in the weapon's own axes, from the model's socket.
    let well = world.model_sockets(BOXES).unwrap()["magazine_well"].position;
    for (n, done) in TIMES.into_iter().enumerate() {
        let empty = n == 4;
        let (p, weapon) = third_person(&mut r, &world, &hf, id, done, empty, front());
        save(&format!("reload-third-hand-{n}.png"), &p);
        let phase = reload::pose_at(done as f32, empty);
        let offsets = r.reload_offsets();
        match phase.magazine_offset().length_squared() {
            0.0 => assert!(
                !offsets.contains_key(&(id, "magazine".to_owned())),
                "{done}: {offsets:?}"
            ),
            _ => {
                let moved = offsets
                    .get(&(id, "magazine".to_owned()))
                    .expect("the magazine moved");
                assert!(
                    (moved.as_dvec3() - phase.magazine_offset().as_dvec3()).length() < 1e-5,
                    "{done}: {moved} against {}",
                    phase.magazine_offset()
                );
            }
        }
        if done == TIMES[2] {
            // At the swap: the magazine's seat is away from the well, down and to the left.
            let at =
                weapon.transform_point3(DVec3::from(well) + phase.magazine_offset().as_dvec3());
            let seat = weapon.transform_point3(DVec3::from(well));
            assert!((at - seat).length() > f64::from(reload::MAGAZINE_OUT_M) && at.y < seat.y);
        }
        if phase.handle_offset().length_squared() > 0.0 {
            assert!(
                offsets.contains_key(&(id, "charging_handle".to_owned())),
                "{done}"
            );
        }
        let p = first_person(&mut r, &world, &hf, id, done, empty);
        save(&format!("reload-first-hand-{n}.png"), &p);
    }
}

/// Without a reload nothing is tilted and nothing moves: the offsets are empty and the weapon
/// is where the hold puts it.
#[test]
fn without_a_reload_nothing_moves() {
    let Some((_guard, mut r)) = gpu() else {
        return;
    };
    r.resize(W, H);
    r.provide_asset(BODY, read(BODY_FILE));
    r.provide_asset(BOXES, box_weapon());
    let (world, hf, id) = soldier(0, &[BOXES]);
    let level = third_person_frame(&mut r, &world, &hf, id, 0.0, false);
    assert!(r.reload_offsets().is_empty());
    r.set_reloads(BTreeMap::new());
    sync(&mut r, &world, &hf);
    let idle = r.hold_of(id).expect("held").weapon.as_dmat4();
    let far = level
        .to_cols_array()
        .iter()
        .zip(idle.to_cols_array())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f64::max);
    assert!(far < 1e-6, "the reload at its start is the hold: {far}");
}

/// The weapon lowered on a toggle, half way up, and in the run's pose, in both persons
/// (`docs/design/held-weapon.md`, *Lowered on a toggle* and *The run pose*): stills, and the
/// numbers: lower than the low ready and off the sights in the third person, low and across
/// through the eyes.
#[test]
fn the_lowered_weapon_and_the_run_s_pose_show_in_both_persons() {
    use gamecraft_render::hold::Down;
    let Some((_guard, mut r)) = gpu() else {
        return;
    };
    r.resize(W, H);
    r.provide_asset(BODY, read(BODY_FILE));
    r.provide_asset(WEAPON, read(WEAPON_FILE));
    let (world, hf, id) = soldier(0, &[WEAPON]);
    let level = {
        r.set_reloads(BTreeMap::new());
        r.set_down(BTreeMap::new());
        r.set_followed_character(None);
        r.set_hidden_character(None);
        r.set_held(None);
        sync(&mut r, &world, &hf);
        // The level pose is where the body poses for the weapon; a picture drawn for that
        // alone until 2026-12-07 was thrown away.
        r.advance(over(), 0.0).unwrap();
        r.hold_of(id).expect("held").weapon.as_dmat4()
    };
    let bore = |w: DMat4| w.transform_vector3(DVec3::NEG_Z).normalize();
    // Where the muzzle is: 0.5 m along the bore from the weapon's origin (the example
    // weapon is about that long).
    let muzzle = |w: DMat4| w.transform_point3(DVec3::new(0.0, 0.0, -0.5));
    let level_muzzle = muzzle(level);
    let mut heights = Vec::new();
    for (name, down) in [
        (
            "lowered",
            Down {
                lowered: 1.0,
                run: 0.0,
            },
        ),
        (
            "half",
            Down {
                lowered: 0.5,
                run: 0.0,
            },
        ),
        (
            "run",
            Down {
                lowered: 0.0,
                run: 1.0,
            },
        ),
    ] {
        r.set_down(BTreeMap::from([(id, down)]));
        sync(&mut r, &world, &hf);
        let p = picture(&mut r, over());
        save(&format!("down-third-{name}.png"), &p);
        let held = r.hold_of(id).expect("held");
        let w = held.weapon.as_dmat4();
        let pitch = bore(w).y.asin().to_degrees();
        assert!(
            pitch < -20.0,
            "{name}: the muzzle is {pitch} degrees from level"
        );
        heights.push((name, muzzle(w).y));
        let p = picture(&mut r, side());
        save(&format!("down-third-side-{name}.png"), &p);
    }
    assert!(
        heights[0].1 < level_muzzle.y - 0.15 && heights[2].1 < level_muzzle.y - 0.15,
        "the muzzle lower than the low ready's ({}): {heights:?}",
        level_muzzle.y
    );
    assert!(
        heights[1].1 > heights[0].1,
        "half way up the muzzle is higher than lowered: {heights:?}"
    );
    // Through the eyes: low and off the sights, the run's pose low and across.
    for (name, down) in [
        (
            "lowered",
            Down {
                lowered: 1.0,
                run: 0.0,
            },
        ),
        (
            "run",
            Down {
                lowered: 0.0,
                run: 1.0,
            },
        ),
    ] {
        r.set_followed_character(Some(id));
        r.set_hidden_character(Some(id));
        r.set_held(Some(Held::settled(true).down(down)));
        r.set_down(BTreeMap::from([(id, down)]));
        sync(&mut r, &world, &hf);
        let p = picture(&mut r, eyes());
        save(&format!("down-first-{name}.png"), &p);
    }
}
