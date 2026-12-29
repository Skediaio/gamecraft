//! Marks on a character and on a rigid body (`docs/design/ballistics.md`, *As built: marks on
//! characters and rigid bodies*) on a real GPU: the numbers, not "it is drawn". A soldier
//! stands 8 m from the origin, facing the camera, and a crate stands beside it. The engine
//! keeps each mark in the frame of what it hit and places it where that is now
//! (`gamecraft_engine::anchored`, `ImpactMark::in_world`,
//! `gamecraft_render::marks::Mark::placed`), and the picture is compared with the same picture
//! without the mark:
//!
//! - a hole in the soldier's chest is a small dark cluster at its own pixel, and it raises no
//!   dust, now or ever (the same picture an hour later);
//! - the soldier moved and turned: the same mark, placed where the body is now, is the same
//!   hole seen from the body's front, and nothing is left where the body stood;
//! - a hole in the crate's near face is drawn with its dust, and when the crate is moved and
//!   turned the hole is on the face as it stands now.
//!
//! The stills are `out/body-marks.png` (the soldier), `out/body-marks-moved.png` and
//! `out/body-marks-crate.png`. The tests skip with one printed line when `headless_gpu()` finds
//! no adapter, and fail instead when `GAMECRAFT_REQUIRE_GPU=1`.

// Integration tests are compiled as their own crate, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them. Picture statistics are not part of the deterministic core.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::marks::{DUST_LIFE_S, Mark};
use gamecraft_render::{
    Camera, Effects, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu,
};
use gamecraft_sim::Sim;
use gamecraft_world::{
    Component, EntityDraft, EntityId, HeightField, Shape, ShapeKind, Terrain, TerrainSource, World,
};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// One test at a time on the GPU: renderers are large and stills share the device.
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

const WIDTH: u32 = 960;
const HEIGHT: u32 = 540;
/// Where the soldier stands.
const SOLDIER_AT: [f64; 3] = [0.0, 0.0, -8.0];
/// Where the crate stands.
const CRATE_AT: [f64; 3] = [3.0, 0.0, -8.0];
/// A round's calibre, millimetres.
const MM: f64 = 7.62;

/// Flat land of 400 m, a soldier facing south (towards a camera at greater z) and a crate of
/// one metre, as the simulation and the picture both have them.
fn scene() -> (World, HeightField, EntityId, EntityId) {
    let mut world = World::new("marks", 2);
    let terrain = Terrain {
        size_m: 400.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 12.0;
    let soldier = world
        .add_entity(EntityDraft {
            name: "Soldier".into(),
            position: SOLDIER_AT,
            components: vec![Component::Character(Default::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let crate_id = world
        .add_entity(EntityDraft {
            name: "Crate".into(),
            position: CRATE_AT,
            components: vec![
                Component::Shape(Shape {
                    visible: true,
                    kind: ShapeKind::Box,
                    size: [1.0, 1.0, 1.0],
                    color: [0.45, 0.33, 0.2],
                    solid: true,
                    ..Shape::default()
                }),
                Component::Body(Default::default()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    world.entity_mut(soldier).unwrap().rotation_y_deg = 180.0;
    (world, hf, soldier, crate_id)
}

/// The marks a round left, read from a simulation of `world` at the end of its second tick
/// (as `play_cmds::note_marks` reads them): a hole in the soldier's chest, on the front of
/// its capsule, and one in the crate's near face, half a metre up.
fn marks_of(
    world: &World,
    soldier: EntityId,
    crate_id: EntityId,
) -> Vec<gamecraft_engine::ImpactMark> {
    let mut sim = Sim::new(world.clone()).expect("a valid world");
    sim.step(2);
    let chest = [SOLDIER_AT[0], 1.4, SOLDIER_AT[2] + 0.3];
    let face = [CRATE_AT[0], 0.5, CRATE_AT[2] + 0.5];
    vec![
        gamecraft_engine::ImpactMark {
            tick: 2,
            point: chest,
            normal: [0.0, 0.0, 1.0],
            material: None,
            calibre_mm: MM,
            exit: false,
            along: None,
            on: gamecraft_engine::anchored(
                &sim,
                |_| None,
                false,
                soldier,
                chest,
                [0.0, 0.0, 1.0],
                None,
            ),
        },
        gamecraft_engine::ImpactMark {
            tick: 2,
            point: face,
            normal: [0.0, 0.0, 1.0],
            material: None,
            calibre_mm: MM,
            exit: false,
            along: None,
            on: gamecraft_engine::anchored(
                &sim,
                |_| None,
                false,
                crate_id,
                face,
                [0.0, 0.0, 1.0],
                None,
            ),
        },
    ]
}

/// The marks placed as `world` has what they stay on, aged `age_s`.
fn placed(marks: &[gamecraft_engine::ImpactMark], world: &World, age_s: f64) -> Vec<Mark> {
    marks
        .iter()
        .map(|m| {
            let at = m
                .in_world(|id| world.entity(id), |_| None, |_| None)
                .expect("placed");
            Mark::placed(gamecraft_engine::PlacedMark {
                age_s,
                ..m.picture(at, 0)
            })
        })
        .collect()
}

/// From 1.2 m in front of `at`, looking at it. A pixel is about 2 mm there.
fn facing(at: [f64; 3], from: [f64; 3]) -> Camera {
    Camera {
        position: from,
        target: at,
        fov_y_deg: 50.0,
    }
}

fn picture(r: &mut WorldRenderer, camera: Camera, marks: Vec<Mark>) -> Picture {
    r.set_effects(&Effects {
        marks,
        ..Effects::default()
    });
    r.render(&PictureRequest {
        width: WIDTH,
        height: HEIGHT,
        camera,
        time_s: 1.0,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

fn pixel_at(p: &Picture, x: i64, y: i64) -> [f64; 3] {
    let i = ((y * i64::from(p.width) + x) * 4) as usize;
    [
        f64::from(p.rgba[i]),
        f64::from(p.rgba[i + 1]),
        f64::from(p.rgba[i + 2]),
    ]
}

fn luminance(rgb: [f64; 3]) -> f64 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

/// How many pixels differ from `b` by more than `threshold` in a channel, and their bounding
/// box (x0, y0, x1, y1); `None` when none.
fn difference(a: &Picture, b: &Picture, threshold: u8) -> Option<([i64; 4], usize)> {
    let w = a.width as usize;
    let mut bbox = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
    let mut count = 0;
    for (i, (pa, pb)) in a
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .enumerate()
    {
        if (0..3).any(|k| pa[k].abs_diff(pb[k]) > threshold) {
            let (x, y) = (i % w, i / w);
            bbox = [
                bbox[0].min(x as i64),
                bbox[1].min(y as i64),
                bbox[2].max(x as i64),
                bbox[3].max(y as i64),
            ];
            count += 1;
        }
    }
    (count > 0).then_some((bbox, count))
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

#[test]
fn a_hole_in_a_soldier_is_on_its_body_and_follows_it_and_raises_no_dust() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (world, hf, soldier, _) = scene();
    let marks = marks_of(&world, soldier, EntityId(0));
    assert!(marks[0].on_body() && marks[0].on.is_some());
    r.sync(&world, Some(&hf));
    // The front of the chest, from 1.2 m in front of it.
    let chest = [0.0, 1.4, -7.7];
    let front = facing(chest, [0.0, 1.4, -6.5]);
    let plain = picture(&mut r, front, Vec::new());
    let fresh = picture(&mut r, front, placed(&marks[..1], &world, 0.1));
    let (bbox, hole_px) = difference(&fresh, &plain, 40).expect("a hole is drawn");
    let (cx, cy) = (i64::from(WIDTH) / 2, i64::from(HEIGHT) / 2);
    println!("hole on the body: {hole_px} px, bbox {bbox:?}");
    assert!((bbox[0]..=bbox[2]).contains(&cx) && (bbox[1]..=bbox[3]).contains(&cy));
    assert!(
        bbox[2] - bbox[0] < 40 && bbox[3] - bbox[1] < 40,
        "small: {bbox:?}"
    );
    assert!(hole_px >= 20, "{hole_px}");
    assert!(
        luminance(pixel_at(&fresh, cx, cy)) < 0.6 * luminance(pixel_at(&plain, cx, cy)),
        "dark against the body"
    );
    // No dust on a body: nothing else changes, and no puff was drawn.
    assert_eq!(r.marks_drawn(), (1, 0), "the hole, and no dust");
    assert_eq!(r.followed_drawn(), 1);
    // The same picture an hour later.
    let later = picture(&mut r, front, placed(&marks[..1], &world, 3600.0));
    assert_eq!(
        difference(&later, &fresh, 0),
        None,
        "a hole on a body stays"
    );
    save("body-marks.png", &fresh);

    // The soldier 4 m west, facing back north: the mark placed where the body is now is on
    // its chest still, seen from in front of it: the same hole.
    let mut moved = world.clone();
    {
        let e = moved.entity_mut(soldier).unwrap();
        e.position = [-4.0, 0.0, -8.0];
        e.rotation_y_deg = 0.0;
    }
    r.sync(&moved, Some(&hf));
    let now = marks[0]
        .in_world(|id| moved.entity(id), |_| None, |_| None)
        .expect("placed");
    assert!((now.point[0] + 4.0).abs() < 1e-9 && (now.point[2] + 8.3).abs() < 1e-9);
    let chest_now = [-4.0, 1.4, -8.3];
    let front_now = facing(chest_now, [-4.0, 1.4, -9.5]);
    let plain_moved = picture(&mut r, front_now, Vec::new());
    let holed_moved = picture(&mut r, front_now, placed(&marks[..1], &moved, 0.1));
    let (_, moved_px) = difference(&holed_moved, &plain_moved, 40).expect("the hole came along");
    println!("hole after the move: {moved_px} px");
    let ratio = moved_px as f64 / hole_px as f64;
    assert!(
        ratio > 0.7 && ratio < 1.4,
        "the same hole on the same body: {moved_px} against {hole_px}"
    );
    save("body-marks-moved.png", &holed_moved);
    // Where the soldier stood there is nothing now.
    let gone_plain = picture(&mut r, front, Vec::new());
    let gone = picture(&mut r, front, placed(&marks[..1], &moved, 0.1));
    assert_eq!(
        difference(&gone, &gone_plain, 0),
        None,
        "no mark left behind"
    );
}

#[test]
fn a_hole_in_a_crate_follows_a_move_and_a_turn_with_its_dust() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (world, hf, _, crate_id) = scene();
    let marks = marks_of(&world, EntityId(0), crate_id);
    assert!(!marks[1].on_body() && marks[1].on.is_some());
    assert!(
        matches!(marks[1].on, Some(gamecraft_engine::Anchor::Entity { .. })),
        "a rigid body keeps its mark in its own frame"
    );
    r.sync(&world, Some(&hf));
    let face = [3.0, 0.5, -7.5];
    let front = facing(face, [3.0, 0.5, -6.3]);
    let plain = picture(&mut r, front, Vec::new());
    let fresh = picture(&mut r, front, placed(&marks[1..], &world, 0.1));
    let (bbox, hole_px) = difference(&fresh, &plain, 40).expect("a hole is drawn");
    let (cx, cy) = (i64::from(WIDTH) / 2, i64::from(HEIGHT) / 2);
    println!("hole on the crate: {hole_px} px, bbox {bbox:?}");
    assert!((bbox[0]..=bbox[2]).contains(&cx) && (bbox[1]..=bbox[3]).contains(&cy));
    assert!(hole_px >= 20, "{hole_px}");
    let (holes, puffs) = r.marks_drawn();
    assert_eq!(holes, 1);
    assert!(puffs > 0, "a crate raises its dust: {puffs}");
    assert_eq!(r.followed_drawn(), 1);
    save("body-marks-crate.png", &fresh);
    // Old: the dust has gone, the hole is the hole.
    let old = picture(
        &mut r,
        front,
        placed(&marks[1..], &world, DUST_LIFE_S + 0.01),
    );
    let (_, old_px) = difference(&old, &plain, 40).expect("the hole stays");
    assert!(
        old_px < hole_px,
        "the dust covers more than the hole alone: {old_px} against {hole_px}"
    );
    // The dust itself, faint as it is, changes far more pixels than the hole.
    let (_, faint) = difference(&fresh, &old, 6).expect("the dust is seen");
    println!("dust on the crate: {faint} px at threshold 6");
    assert!(faint > 3 * old_px, "{faint} against {old_px}");

    // The crate moved to the east side and turned to face east: the hole is on the face as it
    // stands now, seen from in front of it.
    let mut moved = world.clone();
    {
        let e = moved.entity_mut(crate_id).unwrap();
        e.position = [-3.0, 0.0, -8.0];
        e.rotation_y_deg = 90.0;
    }
    r.sync(&moved, Some(&hf));
    let now = marks[1]
        .in_world(|id| moved.entity(id), |_| None, |_| None)
        .expect("placed");
    // (To a millimetre: the crate settled in the simulation with a tilt of a hundredth of a
    // degree.)
    assert!(
        (now.point[0] + 2.5).abs() < 1e-3
            && (now.point[1] - 0.5).abs() < 1e-3
            && (now.point[2] + 8.0).abs() < 1e-3,
        "{:?}",
        now.point
    );
    assert!((now.normal[0] - 1.0).abs() < 1e-3, "{:?}", now.normal);
    let face_now = [-2.5, 0.5, -8.0];
    let front_now = facing(face_now, [-1.3, 0.5, -8.0]);
    let plain_moved = picture(&mut r, front_now, Vec::new());
    let holed_moved = picture(
        &mut r,
        front_now,
        placed(&marks[1..], &moved, DUST_LIFE_S + 0.01),
    );
    let (_, moved_px) = difference(&holed_moved, &plain_moved, 40).expect("the hole came along");
    println!("hole on the crate after the move: {moved_px} px");
    let ratio = moved_px as f64 / old_px as f64;
    assert!(
        ratio > 0.7 && ratio < 1.4,
        "the same hole on the same face: {moved_px} against {old_px}"
    );
}
