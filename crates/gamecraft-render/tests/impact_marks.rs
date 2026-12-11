//! The holes and the dust of impact marks (`docs/design/ballistics.md`, *Impact marks*) on a
//! real GPU: the numbers, not "it is drawn". A wall of plaster-coloured box stands 8 m from
//! the origin; a mark at its face is a 7.62 mm round's entry (a hole of 19 mm and a puff of
//! dust, `gamecraft_render::marks`), and the picture is compared with the same picture
//! without it:
//!
//! - the hole is a small cluster of pixels at the mark's own pixel, much darker than the wall;
//! - within the dust's life the puffs change far more pixels than the hole alone, and the
//!   wall around the hole changes colour under them; they have no hard edge (the change
//!   falls smoothly along a line out of the middle), and they fade out (the strongest change
//!   at the end of the life is a fraction of that at its start); from the end of its life on the
//!   picture is the hole alone, pixel for pixel;
//! - a hole persists: the same picture an hour later;
//! - where a round came out, seen from the far side, the hole is wider than the entry's;
//! - a mark with a number that is not finite draws nothing, and the same marks give the same
//!   picture twice;
//! - a scuff, where a round glanced off, is long along the round's way and narrow across it,
//!   covers fewer pixels than a hole, is darker than the wall and lighter than a hole, and has
//!   no dust.
//!
//! The stills are `out/impact-marks.png`, from 3 m on a plaster wall
//! `out/impact-marks-wall.png`, and of scuffs beside a hole `out/impact-marks-scuff.png`. The tests skip with one printed line when
//! `headless_gpu()` finds no adapter, and fail instead when `GAMECRAFT_REQUIRE_GPU=1`.

// Integration tests are compiled as their own crate, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them. Picture statistics are not part of the deterministic core.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::marks::{
    DUST_LIFE_S, EXIT_HOLE_SCALE, Mark, SCUFF_LENGTH_PER_CALIBRE, SCUFF_WIDTH_PER_CALIBRE,
};
use gamecraft_render::{
    Camera, Effects, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu,
};
use gamecraft_world::{
    Component, EntityDraft, HeightField, Shape, ShapeKind, Terrain, TerrainSource, World,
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
/// The wall's face towards the origin, z.
const FACE_Z: f64 = -8.0;
/// The wall's thickness, metres.
const THICK_M: f64 = 0.2;
/// Where the mark is, on the face.
const AT: [f64; 3] = [0.0, 1.5, FACE_Z];
/// A plaster wall, reddish so that cream dust and a black hole both differ from it.
const WALL: [f32; 3] = [0.55, 0.30, 0.25];

/// Flat land of 400 m and a wall 6 m wide, 3 m tall and 20 cm thick across the view.
fn scene() -> (World, HeightField) {
    scene_of(WALL)
}

/// The same with a wall of another colour.
fn scene_of(color: [f32; 3]) -> (World, HeightField) {
    let mut world = World::new("wall", 1);
    let terrain = Terrain {
        size_m: 400.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 12.0;
    world
        .add_entity(EntityDraft {
            // A shape stands on its position: its base is there, not its middle.
            position: [0.0, 0.0, FACE_Z - THICK_M / 2.0],
            components: vec![Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [6.0, 3.0, THICK_M],
                color,
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf)
}

fn mark(point: [f64; 3], normal: [f64; 3], exit: bool, age_s: f64) -> Mark {
    Mark {
        point,
        normal,
        material: Some("drywall".into()),
        calibre_mm: 7.62,
        exit,
        along: None,
        age_s,
        on_body: false,
        follows: false,
    }
}

/// A scuff on the wall's face: a round glanced off at `point` and went on along `way`.
fn scuff(point: [f64; 3], way: [f64; 3], age_s: f64) -> Mark {
    Mark {
        along: Some(way),
        ..mark(point, [0.0, 0.0, 1.0], false, age_s)
    }
}

/// From the front: 1.2 m off the face, looking at the mark. A pixel is about 2 mm there.
fn front() -> Camera {
    Camera {
        position: [0.0, 1.5, FACE_Z + 1.2],
        target: AT,
        fov_y_deg: 50.0,
    }
}

/// From behind the wall, as close, looking at the far face where a round came out.
fn back() -> Camera {
    Camera {
        position: [0.0, 1.5, FACE_Z - THICK_M - 1.2],
        target: [0.0, 1.5, FACE_Z - THICK_M],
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
        .zip(b.rgba.as_chunks::<4>().0.iter())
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

fn count(a: &Picture, b: &Picture, threshold: u8) -> usize {
    difference(a, b, threshold).map_or(0, |(_, n)| n)
}

/// The mean colour of the pixels in a ring around the picture's centre, between `inner` and
/// `outer` pixels from it (where the dust is, but the hole is not).
fn ring_mean(p: &Picture, inner: i64, outer: i64) -> [f64; 3] {
    let (cx, cy) = (i64::from(WIDTH) / 2, i64::from(HEIGHT) / 2);
    let mut sum = [0.0; 3];
    let mut n = 0.0;
    for y in cy - outer..=cy + outer {
        for x in cx - outer..=cx + outer {
            let d2 = (x - cx).pow(2) + (y - cy).pow(2);
            if d2 >= inner * inner && d2 <= outer * outer {
                let c = pixel_at(p, x, y);
                for k in 0..3 {
                    sum[k] += c[k];
                }
                n += 1.0;
            }
        }
    }
    sum.map(|s| s / n)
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
fn a_hole_and_dust_show_on_the_wall_and_the_dust_goes() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (world, hf) = scene();
    r.sync(&world, Some(&hf));
    let plain = picture(&mut r, front(), Vec::new());

    // The hole alone: a mark whose dust is long gone.
    let fresh = picture(&mut r, front(), vec![mark(AT, [0.0, 0.0, 1.0], false, 1e6)]);
    let (bbox, hole_px) = difference(&fresh, &plain, 40).expect("a hole is drawn");
    let (cx, cy) = (i64::from(WIDTH) / 2, i64::from(HEIGHT) / 2);
    println!("hole: {hole_px} px, bbox {bbox:?}");
    assert!((bbox[0]..=bbox[2]).contains(&cx) && (bbox[1]..=bbox[3]).contains(&cy));
    assert!(
        bbox[2] - bbox[0] < 40 && bbox[3] - bbox[1] < 40,
        "small: {bbox:?}"
    );
    assert!(hole_px >= 20, "{hole_px}");
    assert!(
        luminance(pixel_at(&fresh, cx, cy)) < 0.35 * luminance(pixel_at(&plain, cx, cy)),
        "dark against the wall"
    );

    // Within its life the dust adds a lot more, and the wall round the hole goes towards it.
    let puffing = picture(
        &mut r,
        front(),
        vec![mark(AT, [0.0, 0.0, 1.0], false, DUST_LIFE_S * 0.5)],
    );
    let dust_px = count(&puffing, &plain, 12);
    let ring_plain = ring_mean(&plain, 20, 90);
    let ring_dust = ring_mean(&puffing, 20, 90);
    println!("dust: {dust_px} px; ring {ring_plain:?} -> {ring_dust:?}");
    assert!(dust_px > 20 * hole_px, "{dust_px} against {hole_px}");
    let moved = (0..3)
        .map(|k| (ring_dust[k] - ring_plain[k]).abs())
        .fold(0.0, f64::max);
    assert!(
        moved > 3.0,
        "the wall round the hole is covered by the dust: {ring_plain:?} -> {ring_dust:?}"
    );

    // After its life: the hole alone, pixel for pixel, and an hour later the same.
    let after = picture(
        &mut r,
        front(),
        vec![mark(AT, [0.0, 0.0, 1.0], false, DUST_LIFE_S + 0.01)],
    );
    let later = picture(
        &mut r,
        front(),
        vec![mark(AT, [0.0, 0.0, 1.0], false, 3600.0)],
    );
    assert_eq!(
        difference(&after, &fresh, 0),
        None,
        "no dust after its life"
    );
    assert_eq!(difference(&later, &fresh, 0), None, "a hole stays");

    // The same marks, the same picture.
    let again = picture(
        &mut r,
        front(),
        vec![mark(AT, [0.0, 0.0, 1.0], false, DUST_LIFE_S * 0.5)],
    );
    assert_eq!(difference(&again, &puffing, 0), None);
}

#[test]
fn a_hole_where_a_round_came_out_is_wider_and_marks_that_are_not_numbers_draw_nothing() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (world, hf) = scene();
    r.sync(&world, Some(&hf));
    let far = [0.0, 1.5, FACE_Z - THICK_M];
    let plain_back = picture(&mut r, back(), Vec::new());
    let exit = picture(&mut r, back(), vec![mark(far, [0.0, 0.0, -1.0], true, 5.0)]);
    let entry_like = picture(
        &mut r,
        back(),
        vec![mark(far, [0.0, 0.0, -1.0], false, 5.0)],
    );
    let (_, exit_px) = difference(&exit, &plain_back, 40).expect("an exit hole shows from behind");
    let (_, entry_px) = difference(&entry_like, &plain_back, 40).unwrap();
    println!("exit hole {exit_px} px, an entry's {entry_px} px");
    let ratio = exit_px as f64 / entry_px as f64;
    assert!(
        ratio > 0.7 * EXIT_HOLE_SCALE * EXIT_HOLE_SCALE
            && ratio < 1.4 * EXIT_HOLE_SCALE * EXIT_HOLE_SCALE,
        "the exit hole's area is {EXIT_HOLE_SCALE}^2 times: {ratio}"
    );
    // From the front the same mark faces away and is hidden by the wall.
    let hidden = picture(
        &mut r,
        front(),
        vec![mark(far, [0.0, 0.0, -1.0], true, 0.1)],
    );
    let plain_front = picture(&mut r, front(), Vec::new());
    assert_eq!(count(&hidden, &plain_front, 12), 0, "behind the wall");

    // Hostile marks.
    let bad = vec![
        mark([f64::NAN, 1.5, FACE_Z], [0.0, 0.0, 1.0], false, 0.1),
        mark(AT, [0.0, 0.0, 0.0], false, 0.1),
        mark(AT, [f64::NAN, 0.0, 1.0], true, 0.1),
        Mark {
            calibre_mm: f64::INFINITY,
            ..mark(AT, [0.0, 0.0, 1.0], false, 0.1)
        },
        mark(AT, [0.0, 0.0, 1.0], false, f64::NAN),
    ];
    let plain = picture(&mut r, front(), Vec::new());
    let skipped = picture(&mut r, front(), bad);
    assert_eq!(difference(&skipped, &plain, 0), None);
}

#[test]
fn the_still_of_a_burst_into_a_wall() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (world, hf) = scene();
    r.sync(&world, Some(&hf));
    let camera = Camera {
        position: [0.0, 1.5, FACE_Z + 1.6],
        target: [0.0, 1.5, FACE_Z],
        fov_y_deg: 50.0,
    };
    let plain = picture(&mut r, camera, Vec::new());
    // Five rounds of a burst, the newest the freshest, their dust at its own age, and one
    // of a bigger round in wood.
    let mut marks: Vec<Mark> = (0..5)
        .map(|i| {
            let f = f64::from(i);
            mark(
                [-0.5 + 0.22 * f, 1.5 + 0.05 * f - 0.1, FACE_Z],
                [0.0, 0.0, 1.0],
                false,
                0.55 - 0.12 * f,
            )
        })
        .collect();
    marks.push(Mark {
        material: Some("pine_wood".into()),
        calibre_mm: 12.7,
        ..mark([0.9, 1.4, FACE_Z], [0.0, 0.0, 1.0], false, 0.12)
    });
    let still = picture(&mut r, camera, marks);
    let (bbox, changed) = difference(&still, &plain, 12).unwrap();
    let holes_only = {
        let m: Vec<Mark> = (0..5)
            .map(|i| {
                let f = f64::from(i);
                mark(
                    [-0.5 + 0.22 * f, 1.5 + 0.05 * f - 0.1, FACE_Z],
                    [0.0, 0.0, 1.0],
                    false,
                    9.0,
                )
            })
            .collect();
        picture(&mut r, camera, m)
    };
    let holes_px = count(&holes_only, &plain, 40);
    println!("still: {changed} changed px in {bbox:?}; five holes alone {holes_px} px");
    assert!(changed > holes_px && holes_px >= 5 * 8);
    save("impact-marks.png", &still);
}

/// The change against `plain` of the pixels along a line from the picture's middle to its
/// edge: (the change at each pixel, summed over the channels).
fn profile(a: &Picture, plain: &Picture, dx: i64, dy: i64) -> Vec<i64> {
    // From beyond the hole (about 4 px across its radius): its rim is an edge of its own.
    const HOLE_PX: i64 = 8;
    let (mut x, mut y) = (
        i64::from(WIDTH) / 2 + dx * HOLE_PX,
        i64::from(HEIGHT) / 2 + dy * HOLE_PX,
    );
    let mut out = Vec::new();
    while (0..i64::from(WIDTH)).contains(&x) && (0..i64::from(HEIGHT)).contains(&y) {
        let (pa, pb) = (pixel_at(a, x, y), pixel_at(plain, x, y));
        out.push((0..3).map(|k| (pa[k] - pb[k]).abs()).sum::<f64>() as i64);
        x += dx;
        y += dy;
    }
    out
}

#[test]
fn the_dust_has_no_hard_edge_and_fades_out() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (world, hf) = scene();
    r.sync(&world, Some(&hf));
    let plain = picture(&mut r, front(), Vec::new());
    for age in [0.1, 0.3, 0.5] {
        let dusty = picture(&mut r, front(), vec![mark(AT, [0.0, 0.0, 1.0], false, age)]);
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let line = profile(&dusty, &plain, dx, dy);
            let peak = *line.iter().max().unwrap();
            let step = line.windows(2).map(|w| (w[1] - w[0]).abs()).max().unwrap();
            println!("age {age} direction ({dx},{dy}): peak {peak}, greatest step {step}");
            assert!(peak > 10, "dust is there: {peak}");
            // A hard edge would be a step of most of the puff's own opacity; the hole's rim is
            // small and the soft falloff spreads over tens of pixels.
            assert!(
                step as f64 <= 0.25 * peak as f64 || step <= 12,
                "a step of {step} in a change of {peak} at age {age} along ({dx},{dy})"
            );
        }
    }
    // The dust's own strongest change (beyond the hole) early and late in its life.
    let mut strongest = |age: f64| {
        let dusty = picture(&mut r, front(), vec![mark(AT, [0.0, 0.0, 1.0], false, age)]);
        [(1, 0), (-1, 0), (0, 1), (0, -1)]
            .into_iter()
            .map(|(dx, dy)| *profile(&dusty, &plain, dx, dy).iter().max().unwrap())
            .max()
            .unwrap()
    };
    let (early, late) = (strongest(0.05), strongest(DUST_LIFE_S * 0.95));
    println!("strongest change: early {early}, late {late}");
    assert!(late as f64 <= 0.25 * early as f64, "{late} against {early}");
}

#[test]
fn the_still_of_a_burst_into_a_plaster_wall_from_three_metres() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    // Plaster: the wall's own colour is the dust's family.
    let (world, hf) = scene_of([0.80, 0.77, 0.70]);
    r.sync(&world, Some(&hf));
    let camera = Camera {
        position: [0.0, 1.5, FACE_Z + 3.0],
        target: [0.0, 1.5, FACE_Z],
        fov_y_deg: 50.0,
    };
    let plain = picture(&mut r, camera, Vec::new());
    let burst: Vec<Mark> = (0..6)
        .map(|i| {
            let f = f64::from(i);
            mark(
                [-0.6 + 0.2 * f, 1.5 + 0.06 * (f - 2.5), FACE_Z],
                [0.0, 0.0, 1.0],
                false,
                0.08 + 0.09 * f,
            )
        })
        .collect();
    let still = picture(&mut r, camera, burst);
    let (bbox, changed) = difference(&still, &plain, 6).unwrap();
    println!("plaster wall still: {changed} changed px in {bbox:?}");
    assert!(changed > 100);
    save("impact-marks-wall.png", &still);
}

#[test]
fn a_scuff_is_long_along_the_path_smaller_and_lighter_than_a_hole_and_has_no_dust() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (world, hf) = scene();
    r.sync(&world, Some(&hf));
    let plain = picture(&mut r, front(), Vec::new());
    let hole = picture(&mut r, front(), vec![mark(AT, [0.0, 0.0, 1.0], false, 1e6)]);
    let (cx, cy) = (i64::from(WIDTH) / 2, i64::from(HEIGHT) / 2);

    // The round went on to +x, a little off the wall: the scuff lies across the picture.
    let level = picture(&mut r, front(), vec![scuff(AT, [1.0, 0.0, 0.2], 1e6)]);
    assert_eq!(r.scuffs_drawn(), 1);
    assert_eq!(r.marks_drawn(), (0, 0), "no hole and no dust for a scuff");
    let (bbox, scuff_px) = difference(&level, &plain, 25).expect("a scuff is drawn");
    let (wide, tall) = (bbox[2] - bbox[0] + 1, bbox[3] - bbox[1] + 1);
    println!("scuff along x: {scuff_px} px, {wide} x {tall}, bbox {bbox:?}");
    assert!((bbox[0]..=bbox[2]).contains(&cx) && (bbox[1]..=bbox[3]).contains(&cy));
    assert!(
        wide >= 2 * tall,
        "long along the path ({SCUFF_LENGTH_PER_CALIBRE} to {SCUFF_WIDTH_PER_CALIBRE}): {bbox:?}"
    );
    assert!(wide < 40 && scuff_px >= 12, "small, and there: {bbox:?}");

    // Up the wall: the same scuff turned.
    let upright = picture(&mut r, front(), vec![scuff(AT, [0.0, 1.0, 0.2], 1e6)]);
    let (bbox, upright_px) = difference(&upright, &plain, 25).expect("a scuff is drawn");
    let (wide, tall) = (bbox[2] - bbox[0] + 1, bbox[3] - bbox[1] + 1);
    println!("scuff along y: {upright_px} px, {wide} x {tall}, bbox {bbox:?}");
    assert!(tall >= 2 * wide, "long up the wall: {bbox:?}");

    // Smaller than a hole, darker than the wall, lighter than a hole.
    let hole_px = count(&hole, &plain, 25);
    println!("a hole: {hole_px} px");
    assert!(scuff_px < hole_px, "{scuff_px} against a hole's {hole_px}");
    let (wall_l, hole_l, scuff_l) = (
        luminance(pixel_at(&plain, cx, cy)),
        luminance(pixel_at(&hole, cx, cy)),
        luminance(pixel_at(&level, cx, cy)),
    );
    println!("luminance: wall {wall_l:.1}, scuff {scuff_l:.1}, hole {hole_l:.1}");
    assert!(scuff_l < 0.85 * wall_l, "{scuff_l} against {wall_l}");
    assert!(scuff_l > 1.3 * hole_l, "{scuff_l} against {hole_l}");

    // No dust: a fresh scuff is the old one, pixel for pixel, and the same again.
    let fresh = picture(&mut r, front(), vec![scuff(AT, [1.0, 0.0, 0.2], 0.1)]);
    assert_eq!(
        difference(&fresh, &level, 0),
        None,
        "a scuff raises no dust"
    );
    assert_eq!(r.marks_drawn(), (0, 0));

    // A way with no direction along the wall, or one that is not a number, draws nothing.
    let bad = vec![
        scuff(AT, [0.0, 0.0, 1.0], 0.1),
        scuff(AT, [0.0; 3], 0.1),
        scuff(AT, [f64::NAN, 1.0, 0.0], 0.1),
        scuff([f64::INFINITY, 1.5, FACE_Z], [1.0, 0.0, 0.0], 0.1),
    ];
    let skipped = picture(&mut r, front(), bad);
    assert_eq!(r.scuffs_drawn(), 0);
    assert_eq!(difference(&skipped, &plain, 0), None);
}

#[test]
fn the_still_of_scuffs_beside_a_hole_on_a_wall() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    // Plaster, pale: a grey scuff and a black hole both show on it.
    let (world, hf) = scene_of([0.80, 0.77, 0.70]);
    r.sync(&world, Some(&hf));
    // From 60 cm: a pixel is about a millimetre on the wall.
    let camera = Camera {
        position: [0.0, 1.5, FACE_Z + 0.6],
        target: [0.0, 1.5, FACE_Z],
        fov_y_deg: 50.0,
    };
    let plain = picture(&mut r, camera, Vec::new());
    // Left to right: a scuff level along the wall, one rising, one steep, a hole of the same
    // round for the size, and the scuff of a 12.7 mm round.
    let marks = vec![
        scuff([-0.30, 1.5, FACE_Z], [1.0, 0.0, 0.15], 3.0),
        scuff([-0.15, 1.5, FACE_Z], [1.0, 0.6, 0.15], 3.0),
        scuff([0.0, 1.5, FACE_Z], [0.2, 1.0, 0.15], 3.0),
        mark([0.15, 1.5, FACE_Z], [0.0, 0.0, 1.0], false, 3.0),
        Mark {
            calibre_mm: 12.7,
            ..scuff([0.30, 1.5, FACE_Z], [1.0, -0.3, 0.15], 3.0)
        },
    ];
    let still = picture(&mut r, camera, marks);
    assert_eq!(r.scuffs_drawn(), 4);
    assert_eq!(r.marks_drawn(), (1, 0));
    let (bbox, changed) = difference(&still, &plain, 25).unwrap();
    println!("scuff still: {changed} changed px in {bbox:?}");
    // The five marks span the 60 cm they are laid over (a pixel is about 1 mm), in a low band.
    assert!(
        bbox[2] - bbox[0] > 400 && bbox[3] - bbox[1] < 120,
        "{bbox:?}"
    );
    assert!(changed > 5 * 40, "{changed}");
    save("impact-marks-scuff.png", &still);
}
