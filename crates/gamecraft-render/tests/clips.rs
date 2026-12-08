//! Named clips driven by the simulation (`docs/design/clips.md`): the example weapon
//! (`examples/models/example-weapon.glb`, made by `tools/models/example_weapon.py`) loads with
//! its clips, its parts and its sockets; a clip authored on the finest level of a part moves
//! every level; a shot's clip is fitted to the launcher's numbers, on the renderer's
//! bookkeeping and in a picture. The GPU test skips without an adapter (and fails with
//! `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_project::model::{inspect, split_glb};
use gamecraft_render::keyframes;
use gamecraft_render::model;
use gamecraft_render::{
    Camera, Clip, Cycle, Picture, PictureRequest, Play, Shot, WorldRenderer, encode_png,
    headless_gpu,
};
use gamecraft_world::{Component, EntityDraft, EntityId, Model, World};
use glam::Vec3;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());
const ASSET: &str = "models/example-weapon.glb";
/// How far the bolt carrier travels back in `fire`, `charge` and `reload_empty`: the script's
/// `BACK_M`.
const BACK_M: f64 = 0.10;
/// Where the example weapon stands: its magazine hangs 10 cm below its origin.
const AT: [f64; 3] = [0.0, 0.3, 0.0];

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn weapon() -> Vec<u8> {
    let path = repo().join("examples/models/example-weapon.glb");
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The file's node names, in the file's order.
fn node_names(bytes: &[u8]) -> Vec<String> {
    let json = split_glb(bytes).expect("the JSON of the .glb").0;
    let root: serde_json::Value = serde_json::from_slice(json).expect("the JSON reads");
    root["nodes"]
        .as_array()
        .expect("the nodes")
        .iter()
        .map(|n| {
            n["name"]
                .as_str()
                .or_else(|| n["mesh"].as_u64().map(|_| ""))
                .unwrap_or("")
                .to_string()
        })
        .collect()
}

fn node_of(names: &[String], name: &str) -> usize {
    names
        .iter()
        .position(|n| n == name)
        .unwrap_or_else(|| panic!("no node `{name}` in {:?}", names))
}

fn gpu() -> Option<(MutexGuard<'static, ()>, wgpu::Device, wgpu::Queue)> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some((guard, device.clone(), queue.clone())),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

/// A world with the example weapon on one entity, in still air under a clear sky.
fn world() -> (World, EntityId) {
    let mut w = World::new("clips", 1);
    w.environment.wind_speed_mps = 0.0;
    w.environment.cloud_cover = 0.0;
    let id = w
        .add_entity(EntityDraft {
            name: "Example weapon".into(),
            position: AT,
            components: vec![Component::Model(Model::of(ASSET))],
            ..EntityDraft::default()
        })
        .unwrap();
    (w, id)
}

/// From the weapon's right side, 1 m away, at the height of the bolt carrier: its travel
/// back (along +z) is a move to the left of the picture.
fn side() -> Camera {
    Camera {
        position: [AT[0] + 1.0, AT[1] + 0.155, AT[2] - 0.10],
        target: [AT[0], AT[1] + 0.155, AT[2] - 0.10],
        fov_y_deg: 40.0,
    }
}

fn picture(r: &mut WorldRenderer, camera: Camera, time_s: f64) -> Picture {
    r.render(&PictureRequest {
        width: 320,
        height: 240,
        camera,
        time_s,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

/// The pixel column and row of `point` in a 320 x 240 picture of `camera`.
fn pixel(camera: &Camera, point: [f64; 3]) -> (usize, usize) {
    let [x, y] = camera.project(point, 320.0 / 240.0).expect("in front");
    (
        ((x + 1.0) * 0.5 * 320.0).round() as usize,
        ((1.0 - y) * 0.5 * 240.0).round() as usize,
    )
}

/// Mean luma of a 7 x 7 square of pixels around (`x`, `y`).
fn luma_around(p: &Picture, x: usize, y: usize) -> f64 {
    let mut sum = 0.0;
    let mut n = 0;
    for row in y.saturating_sub(3)..(y + 4).min(240) {
        for col in x.saturating_sub(3)..(x + 4).min(320) {
            let i = (row * 320 + col) * 4;
            sum +=
                (f64::from(p.rgba[i]) + f64::from(p.rgba[i + 1]) + f64::from(p.rgba[i + 2])) / 3.0;
            n += 1;
        }
    }
    sum / n as f64
}

fn differing(a: &Picture, b: &Picture) -> usize {
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 2))
        .count()
}

fn save(name: &str, p: &Picture) {
    let dir =
        std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(|| repo().join("out"), PathBuf::from);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

// ------------------------------------------------------------------------- on the CPU

/// The script's file lists its nine clips with their lengths and channels (the seven a
/// launcher's events play and the two a held part keeps: `cover_open`, `bolt_back`), its
/// parts with two levels for the big ones, its sockets, and nothing is wrong with it
/// (`asset.list` says the same).
#[test]
fn the_example_weapon_lists_its_clips_parts_and_sockets() {
    let bytes = weapon();
    let summary = inspect(&bytes, &|_: &str| None).expect("the model reads");
    let clips: Vec<(&str, usize)> = summary
        .animations
        .iter()
        .map(|a| (a.name.as_str(), a.channels))
        .collect();
    // In the order of the file, as the script made them; as a set, the agreed names.
    let mut sorted = clips.clone();
    sorted.sort_unstable();
    assert_eq!(
        sorted,
        vec![
            ("bolt_back", 1),
            ("charge", 2),
            ("cover_open", 1),
            ("dry", 1),
            ("fire", 3),
            ("reload", 1),
            ("reload_empty", 3),
            ("selector_auto", 1),
            ("selector_semi", 1),
        ]
    );
    assert_eq!(
        clips.first().map(|c| c.0),
        Some("bolt_back"),
        "the file's order"
    );
    // The durations are the files' f32 seconds: within a hair of the script's.
    for (name, seconds) in [
        ("bolt_back", 0.2),
        ("charge", 0.5),
        ("cover_open", 0.08),
        ("dry", 0.15),
        ("fire", 0.12),
        ("reload", 0.9),
        ("reload_empty", 1.5),
        ("selector_auto", 0.25),
        ("selector_semi", 0.25),
    ] {
        let a = summary
            .animations
            .iter()
            .find(|a| a.name == name)
            .unwrap_or_else(|| panic!("{name}"));
        assert!(
            (a.duration_s - seconds).abs() < 1e-5,
            "{}: {}",
            a.name,
            a.duration_s
        );
    }
    for part in [
        "receiver_LOD0",
        "receiver_LOD1",
        "barrel_LOD0",
        "stock_LOD1",
        "bolt_carrier_LOD0",
        "bolt_carrier_LOD1",
        "charging_handle",
        "trigger",
        "selector",
        "magazine_LOD0",
        "magazine_LOD1",
        "round_top",
        "case",
        "port_cover",
        "socket_muzzle",
        "socket_eject_port",
        "socket_magazine_well",
        "socket_sight",
        "socket_grip_r",
        "socket_handguard",
    ] {
        assert!(
            summary.nodes.iter().any(|n| n == part),
            "{part}: {:?}",
            summary.nodes
        );
    }
    assert_eq!(summary.lod.levels, 2, "two levels of detail");
    assert!(
        summary.lod.warnings.is_empty(),
        "{:?}",
        summary.lod.warnings
    );
    assert!(summary.warnings().is_empty(), "{:?}", summary.warnings());
    // The renderer's reader agrees, and finds nothing to say.
    let data = model::parse(&bytes, &|_: &str| None).expect("the renderer reads it");
    assert!(data.warnings.is_empty(), "{:?}", data.warnings);
    let animation = data.animation.as_ref().expect("animated");
    let mut names: Vec<&str> = animation.clips.iter().map(|c| c.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "bolt_back",
            "charge",
            "cover_open",
            "dry",
            "fire",
            "reload",
            "reload_empty",
            "selector_auto",
            "selector_semi"
        ]
    );
    for clip in &animation.clips {
        clip.validate().expect("a valid clip");
    }
    let fire = &animation.clips[animation.clip("fire").expect("fire")];
    assert!(
        (f64::from(fire.duration) - 0.12).abs() < 1e-6,
        "{}",
        fire.duration
    );
}

/// The clips are authored on the finest level of each part (`bolt_carrier_LOD0`,
/// `magazine_LOD0`) and move every level: the coarser level stands in for the finest and
/// moves with the same node, the top round with its magazine, the parts that are one level
/// alone with themselves. The pose at the middle of `fire` is the bolt back 10 cm, exactly
/// where the script put it.
#[test]
fn a_clip_authored_on_the_finest_level_moves_every_level() {
    let bytes = weapon();
    let names = node_names(&bytes);
    let (bolt0, bolt1, mag0, mag1, round, handle) = (
        node_of(&names, "bolt_carrier_LOD0"),
        node_of(&names, "bolt_carrier_LOD1"),
        node_of(&names, "magazine_LOD0"),
        node_of(&names, "magazine_LOD1"),
        node_of(&names, "round_top"),
        node_of(&names, "charging_handle"),
    );
    let data = model::parse(&bytes, &|_: &str| None).expect("the renderer reads it");
    let a = data.animation.as_ref().expect("animated");
    // The channels sit on the finest levels alone: the coarser ones are not keyed.
    assert!(a.animated.contains(&bolt0) && !a.animated.contains(&bolt1));
    assert!(a.animated.contains(&mag0) && !a.animated.contains(&mag1));
    // Every level of the bolt carrier moves with the finest node: the same mover.
    assert_eq!(a.mover_of(bolt0), Some(bolt0));
    assert_eq!(a.mover_of(bolt1), Some(bolt0), "LOD1 stands in for LOD0");
    assert_eq!(a.mover_of(mag0), Some(mag0));
    assert_eq!(a.mover_of(mag1), Some(mag0));
    assert_eq!(
        a.mover_of(round),
        Some(mag0),
        "the top round rides its magazine"
    );
    // The prims of both levels are the finest node's movers: one channel, all levels.
    let movers_of = |node: usize| data.prims.iter().filter(|p| p.mover == Some(node)).count();
    assert_eq!(movers_of(bolt0), 2, "LOD0 and LOD1 of the bolt carrier");
    assert_eq!(
        movers_of(mag0),
        3,
        "LOD0 and LOD1 of the magazine, and the top round"
    );
    assert_eq!(movers_of(handle), 1, "the charging handle is one level");

    // The pose: at 60 ms into `fire` the bolt is back 10 cm, at the clip's start and end
    // home; its coarser level is not keyed itself and is drawn by the same motion.
    let fire = &a.clips[a.clip("fire").expect("fire")];
    let at = |t: f64| keyframes::sample(&a.rig, fire, t, false);
    let home = at(0.0);
    assert_eq!(home[bolt0].translation, a.rig.rest[bolt0].translation);
    let rest = f64::from(a.rig.rest[bolt0].translation[2]);
    let back = at(0.06);
    let moved = f64::from(back[bolt0].translation[2]);
    assert!(
        (moved - (rest + BACK_M)).abs() < 1e-6,
        "{moved} from {rest}"
    );
    assert_eq!(
        back[bolt1].translation, a.rig.rest[bolt1].translation,
        "LOD1 is not keyed"
    );
    assert_eq!(
        at(0.12)[bolt0].translation,
        home[bolt0].translation,
        "home at the end"
    );
    // The mover of either level is turned by the finest node's model-space motion: a
    // translation of 10 cm back, the same for both levels.
    let rest_space = a.rig.rest_space();
    let space = a.rig.space(&back);
    let motion0 = space[bolt0] * rest_space[bolt0].inverse();
    let delta = motion0.transform_point3(Vec3::ZERO);
    assert!(
        (f64::from(delta.z) - BACK_M).abs() < 1e-5 && delta.x.abs() < 1e-6 && delta.y.abs() < 1e-6,
        "{delta:?}"
    );
    // The levels rest at the same place, so the same motion puts them both 10 cm back.
    assert_eq!(rest_space[bolt1], rest_space[bolt0]);

    // The top round follows its magazine down 25 cm at the middle of `reload`.
    let reload = &a.clips[a.clip("reload").expect("reload")];
    let down = keyframes::sample(&a.rig, reload, 0.4, false);
    let by = f64::from(down[mag0].translation[1]) - f64::from(a.rig.rest[mag0].translation[1]);
    assert!((by + 0.25).abs() < 1e-6, "{by}");
    assert_eq!(
        down[round].translation, a.rig.rest[round].translation,
        "at rest in its parent's frame"
    );
    let round_space = a.rig.space(&down);
    let round_by = (round_space[round] * rest_space[round].inverse()).transform_point3(Vec3::ZERO);
    assert!((round_by.y + 0.25).abs() < 1e-5, "{round_by:?}");
}

/// A clip keyed on a coarser level is the part's clip: a small file with `bolt_LOD0` and
/// `bolt_LOD1`, `fire` keyed on both levels (the finest's channel plays, the other goes with a
/// line) and `charge` keyed on the coarse level alone (moved to the finest node); every level
/// of the bolt moves with that node.
#[test]
fn a_clip_keyed_on_a_coarser_level_is_the_parts_clip() {
    use gamecraft_project::textures::pack_glb;
    use serde_json::json;
    let mut bin: Vec<u8> = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let mut push = |values: &[f32], kind: &str, count: usize, bounds: Option<[f32; 3]>| -> usize {
        let offset = bin.len();
        for v in values {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        views.push(json!({"buffer": 0, "byteOffset": offset, "byteLength": bin.len() - offset}));
        let mut accessor = json!({"bufferView": views.len() - 1, "componentType": 5126, "count": count, "type": kind});
        if let Some(b) = bounds {
            accessor["min"] = json!(b);
            accessor["max"] = json!(b.map(|c| c + 1.0));
        }
        accessors.push(accessor);
        accessors.len() - 1
    };
    let cube_at = |x: f32| -> Vec<f32> {
        let corner = |i: u32| [x + (i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2 & 1) as f32];
        [
            1, 0, 2, 3, 2, 0, 4, 5, 6, 7, 6, 5, 2, 0, 4, 6, 4, 0, 5, 1, 7, 3, 7, 1, 6, 7, 2, 3, 2,
            7, 0, 1, 4, 5, 4, 1,
        ]
        .iter()
        .flat_map(|&i| corner(i))
        .collect()
    };
    let lod0 = push(&cube_at(0.0), "VEC3", 36, Some([0.0; 3]));
    let lod1 = push(&cube_at(2.0), "VEC3", 36, Some([2.0, 0.0, 0.0]));
    let times = push(&[0.0, 0.1], "SCALAR", 2, None);
    let values = push(&[0.0, 0.0, 0.0, 0.0, 0.0, 0.1], "VEC3", 2, None);
    let channel =
        |node: usize| json!({"sampler": 0, "target": {"node": node, "path": "translation"}});
    let sampler = json!({"input": times, "output": values, "interpolation": "LINEAR"});
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [
            {"name": "weapon", "children": [1, 2]},
            {"name": "bolt_LOD0", "mesh": 0},
            {"name": "bolt_LOD1", "mesh": 1},
        ],
        "meshes": [
            {"primitives": [{"attributes": {"POSITION": lod0}}]},
            {"primitives": [{"attributes": {"POSITION": lod1}}]},
        ],
        "animations": [
            {"name": "fire", "samplers": [sampler], "channels": [channel(1), channel(2)]},
            {"name": "charge", "samplers": [sampler], "channels": [channel(2)]},
        ],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": views,
        "accessors": accessors,
    });
    let bytes = pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap();
    let data = model::parse(&bytes, &|_: &str| None).expect("it reads");
    let a = data.animation.as_ref().expect("animated");
    assert_eq!(
        data.warnings,
        vec![
            "animation `fire` has a channel on bolt_LOD0 and on bolt_LOD1, two levels of one part: the first plays"
        ]
    );
    let (fire, charge) = (
        &a.clips[a.clip("fire").unwrap()],
        &a.clips[a.clip("charge").unwrap()],
    );
    assert_eq!(fire.channels.len(), 1, "the coarser level's channel went");
    assert_eq!(charge.channels.len(), 1);
    assert_eq!(
        (fire.channels[0].node, charge.channels[0].node),
        (1, 1),
        "both on the finest"
    );
    assert_eq!(a.animated, [1].into_iter().collect());
    assert_eq!(a.mover_of(2), Some(1), "LOD1 moves with LOD0");
    assert_eq!(a.mover_of(1), Some(1));
    let keyed = keyframes::sample(&a.rig, charge, 0.1, false);
    assert_eq!(keyed[1].translation, [0.0, 0.0, 0.1]);
    assert_eq!(keyed[2].translation, a.rig.rest[2].translation);
}

// ------------------------------------------------------------------------- on the GPU

/// A shot of a launcher of `rate_s` 0.075 fits the 0.12 s `fire` to 0.075 s: the play says
/// so, and a picture of the weapon at the start of the play is the one at rest, at half the
/// cycle (37.5 ms) the bolt carrier is back the authored 10 cm (33 px to the left at 1 m),
/// and from 75 ms on all is at rest again and the play is forgotten. Without the launcher's
/// numbers the clip plays as authored: the bolt is back at 60 ms and home at 120 ms. The
/// stills are written next to the others (`render-example-weapon-{rest,middle}.png`).
#[test]
fn a_shots_clip_is_fitted_to_the_launchers_cycle_and_shown_in_the_picture() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut r = WorldRenderer::new_for_stills(device, queue);
    r.provide_asset(ASSET, weapon());
    let (w, id) = world();
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    let camera = side();
    let rest = picture(&mut r, camera, 0.0);
    save("render-example-weapon-rest.png", &rest);

    // The bolt carrier's centre, world metres, at rest and 10 cm back; where the camera puts
    // them in the picture.
    let bolt_at = |dz: f64| [AT[0], AT[1] + 0.155, AT[2] - 0.10 + dz];
    let (x0, y0) = pixel(&camera, bolt_at(0.0));
    let (x1, y1) = pixel(&camera, bolt_at(BACK_M));
    let shift_px = x0 as i64 - x1 as i64;
    println!("BOLT rest at ({x0}, {y0}), back at ({x1}, {y1}): {shift_px} px for {BACK_M} m");
    assert!((28..=36).contains(&shift_px), "{shift_px} px");
    assert_eq!(y0, y1, "it travels along the picture's rows");

    let cycle = Cycle {
        rate_s: 0.075,
        reload_s: 2.4,
    };
    r.shot(id, Shot::Fire, 1.0, AT, Some(cycle));
    let plays = r.playback().plays().to_vec();
    assert_eq!(plays.len(), 1, "the flash and the kick are no play");
    assert_eq!(plays[0].entity, id);
    assert_eq!(plays[0].clip, Clip::of(Shot::Fire));
    assert_eq!(plays[0].fit_s, Some(0.075));
    assert_eq!(plays[0].start_s, 1.0);
    // A reload is fitted to the reload, a dry pull to nothing; without a launcher, nothing.
    assert_eq!(Shot::Reload.fit(Some(cycle)), Some(2.4));
    assert_eq!(Shot::Dry.fit(Some(cycle)), None);
    assert_eq!(Shot::Fire.fit(None), None);

    // Without the kick and the flash (a play of the clip alone), the pictures: the start is
    // the rest, half way the bolt is back, from the end of the cycle on rest again.
    let fitted = Play {
        entity: id,
        clip: Clip::of(Shot::Fire),
        start_s: 1.0,
        fit_s: Some(0.075),
        looped: false,
    };
    r.playback_mut_for_test().clear();
    assert!(r.play(fitted.clone()));
    assert_eq!(
        differing(&picture(&mut r, camera, 1.0), &rest),
        0,
        "the start is rest"
    );
    let middle = picture(&mut r, camera, 1.0 + 0.0375);
    save("render-example-weapon-middle.png", &middle);
    let changed = differing(&middle, &rest);
    println!("MIDDLE {changed} pixels differ from rest");
    assert!(changed > 300, "{changed}");
    // The bolt carrier is the grey bar (luma 120 to 160) between the dark receiver (under
    // 90) and the sky (over 170) at its row: at rest where it rests, half way where it goes.
    let (rest_here, rest_there) = (luma_around(&rest, x0, y0), luma_around(&rest, x1, y1));
    let (mid_here, mid_there) = (luma_around(&middle, x0, y0), luma_around(&middle, x1, y1));
    println!(
        "LUMA where the bolt rests / where it goes: rest picture {rest_here} / {rest_there}, \
         middle {mid_here} / {mid_there}"
    );
    let is_bolt = |v: f64| (120.0..170.0).contains(&v);
    let is_sky = |v: f64| v > 170.0;
    assert!(
        is_bolt(rest_here) && is_sky(rest_there),
        "at rest the bolt is where it rests"
    );
    assert!(
        is_sky(mid_here) && is_bolt(mid_there),
        "half way the bolt is 10 cm back"
    );
    assert!((mid_there - rest_here).abs() < 15.0, "the same bar, moved");
    // Measured off the picture: the bar's left edge along its row, at rest and half way.
    let left_edge = |p: &Picture| {
        (0..320)
            .find(|&x| {
                let v = luma_around(p, x, y0);
                is_bolt(v) && is_bolt(luma_around(p, x + 4, y0))
            })
            .unwrap_or(usize::MAX)
    };
    let (edge_rest, edge_mid) = (left_edge(&rest), left_edge(&middle));
    let measured = edge_rest as i64 - edge_mid as i64;
    println!("BOLT left edge at rest x={edge_rest}, half way x={edge_mid}: {measured} px");
    assert!(
        (measured - shift_px).abs() <= 3,
        "{measured} px against the projected {shift_px} px"
    );
    // Still short of home a millisecond before the cycle ends (the clip's last keys bring
    // it home), then from 75 ms on at rest, and forgotten.
    assert!(differing(&picture(&mut r, camera, 1.074), &rest) > 0);
    assert!(
        differing(&picture(&mut r, camera, 1.075), &rest) > 0,
        "the last keys"
    );
    assert_eq!(
        differing(&picture(&mut r, camera, 1.076), &rest),
        0,
        "home as the cycle ends"
    );
    assert!(r.playback().plays().is_empty(), "{:?}", r.playback());

    // As authored (no launcher): the bolt is back at 60 ms, home from 120 ms on, and the play
    // lives until then.
    assert!(r.play(Play {
        fit_s: None,
        ..fitted.clone()
    }));
    assert!(
        differing(&picture(&mut r, camera, 1.06), &rest) > 300,
        "back at 60 ms"
    );
    assert_eq!(r.playback().plays().len(), 1);
    assert_eq!(
        differing(&picture(&mut r, camera, 1.12), &rest),
        0,
        "home at 120 ms"
    );
    assert!(r.playback().plays().is_empty());
}
