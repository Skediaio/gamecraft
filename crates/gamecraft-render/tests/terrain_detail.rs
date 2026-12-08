//! Terrain surface detail on a real GPU: a layer's `material` shows its image near the eye
//! and fades to the layer's flat colour by its `fade_m`; a layer whose image is missing is its
//! flat colour, exactly, and said; a road's `ruts` darken and sink its wheel tracks and change
//! nothing else of its picture; a road's markings follow its ruts: the paint in a rut is on
//! the sunk surface, seen from above and from the side. The tests skip without an adapter (and
//! fail with `GAMECRAFT_REQUIRE_GPU=1`). They write `out/terrain-detail-near.png` (eye height:
//! the ground up close shows its image, the ground afar is the flat colour),
//! `out/terrain-detail-top-8m.png`, `-24m.png` and `-160m.png` (the same ground from three
//! heights: full, half and none of the detail), `out/terrain-detail-ruts.png` and
//! `out/terrain-detail-ruts-plain.png` (a dirt lane with and without ruts),
//! `out/terrain-detail-ruts-markings.png` and `out/terrain-detail-markings.png` (the lane
//! with a line on its middle and one in a rut, with and without ruts, from its side) and
//! `out/terrain-detail-ruts-markings-top.png` for a person to look at.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::{
    Component, EntityDraft, HeightField, Road, RoadEnds, RoadMarking, RoadRuts, Terrain,
    TerrainLayer, TerrainLayerMaterial, TerrainSource, World, limits::MARKING_LIFT_M,
};
use std::sync::{Mutex, MutexGuard, OnceLock};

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

/// A flat world of 600 m at noon with one painted layer, `grass`, and its height field.
fn grassland(material: Option<TerrainLayerMaterial>) -> (World, HeightField) {
    let mut world = World::new("field", 1);
    world.terrain = Some(Terrain {
        size_m: 600.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        layers: vec![TerrainLayer {
            made_of: None,
            name: "grass".into(),
            color: [0.08, 0.22, 0.04],
            roughness: 0.9,
            material,
        }]
        .into(),
        ..Default::default()
    });
    world.environment.time_of_day_h = 12.0;
    let hf = world.terrain.as_ref().unwrap().build().unwrap();
    (world, hf)
}

/// Sets the material of the `grass` layer and rebuilds the height field.
fn set_material(world: &mut World, material: Option<TerrainLayerMaterial>) -> HeightField {
    let terrain = world.terrain.as_mut().unwrap();
    terrain.layers.first_mut().unwrap().material = material;
    terrain.build().unwrap()
}

fn request(width: u32, height: u32, camera: Camera) -> PictureRequest {
    PictureRequest {
        width,
        height,
        camera,
        time_s: 1.0,
        shadow_filter: None,
        exposure: None,
    }
}

/// A checkerboard of 8 by 8 squares, light and dark green, as a PNG: one tile of it over
/// green ground alternates light and dark at a quarter of the tile.
fn checker_png() -> Vec<u8> {
    let side = 64;
    let img = image::RgbaImage::from_fn(side, side, |x, y| {
        if (x / 8 + y / 8) % 2 == 0 {
            image::Rgba([205, 235, 170, 255])
        } else {
            image::Rgba([40, 60, 25, 255])
        }
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    img.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

fn luminance(rgb: [u8; 3]) -> f64 {
    0.2126 * f64::from(rgb[0]) + 0.7152 * f64::from(rgb[1]) + 0.0722 * f64::from(rgb[2])
}

/// The standard deviation of the luminance over the rows `rows`, in the half of the width
/// round the centre, in levels of 0 to 255: how much the ground there varies.
fn luma_spread_rows(p: &Picture, rows: std::ops::Range<usize>) -> f64 {
    let w = p.width as usize;
    let mut values = Vec::new();
    for y in rows {
        for x in w / 4..w * 3 / 4 {
            let i = (y * w + x) * 4;
            values.push(luminance([p.rgba[i], p.rgba[i + 1], p.rgba[i + 2]]));
        }
    }
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    (values.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / values.len() as f64).sqrt()
}

/// The luminance spread of the middle of a picture: [`luma_spread_rows`] over the half of its
/// height round the centre.
fn luma_spread(p: &Picture) -> f64 {
    let h = p.height as usize;
    luma_spread_rows(p, h / 4..h * 3 / 4)
}

/// Writes a picture to `out/` at the workspace root, or to `GAMECRAFT_OUT_DIR` when set.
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

/// The picture of one warm-up frame and the next, so that nothing of the first frame's
/// uploads is in it.
fn settle(
    r: &mut WorldRenderer,
    world: &World,
    hf: &HeightField,
    shot: &PictureRequest,
) -> Picture {
    let problems = r.sync(world, Some(hf));
    assert!(problems.is_empty(), "{problems:?}");
    let _ = r.render(shot).unwrap();
    let p = r.render(shot).unwrap();
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    p
}

/// The mean luminance at a world point on the ground, over a square of `(2 half + 1)` pixels.
fn luma_at(p: &Picture, camera: &Camera, point: [f64; 3], half: i64) -> f64 {
    let aspect = f64::from(p.width) / f64::from(p.height);
    let [x, y] = camera.project(point, aspect).expect("the point is in view");
    let px = ((x * 0.5 + 0.5) * f64::from(p.width)) as i64;
    let py = ((0.5 - y * 0.5) * f64::from(p.height)) as i64;
    let mut sum = 0.0;
    let mut n = 0.0;
    for yy in py - half..=py + half {
        for xx in px - half..=px + half {
            assert!(
                (0..i64::from(p.width)).contains(&xx) && (0..i64::from(p.height)).contains(&yy),
                "{point:?} is inside the picture"
            );
            let i = (yy as usize * p.width as usize + xx as usize) * 4;
            sum += luminance([p.rgba[i], p.rgba[i + 1], p.rgba[i + 2]]);
            n += 1.0;
        }
    }
    sum / n
}

#[test]
fn a_layer_s_material_shows_its_image_near_the_eye_and_fades_far_away() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let material = TerrainLayerMaterial {
        base: Some("terrain/turf.png".into()),
        normal: None,
        tile_m: 2.0,
        strength: 1.0,
        fade_m: 30.0,
    };
    // The image is in the pack before the world names it.
    r.provide_asset("terrain/turf.png", checker_png());
    let (mut world, mut hf) = grassland(None);
    // Straight down from three heights: 8 m (the detail at full strength: the fade starts at
    // 0.6 x 30 m), 24 m (half of it: smoothstep(18, 30, 24) is one half) and 160 m (none).
    let top = |height: f64| Camera {
        position: [0.0, height, 0.0],
        target: [0.0, 0.0, 0.0],
        fov_y_deg: 15.0,
    };
    let shots: Vec<PictureRequest> = [8.0, 24.0, 160.0]
        .into_iter()
        .map(|h| request(480, 270, top(h)))
        .collect();
    let plain: Vec<Picture> = shots
        .iter()
        .map(|s| settle(&mut r, &world, &hf, s))
        .collect();
    let plain_spread: Vec<f64> = plain.iter().map(luma_spread).collect();
    println!("without a material: spread {plain_spread:?}");
    assert!(
        plain_spread.iter().all(|s| *s < 3.0),
        "flat ground varies little: {plain_spread:?}"
    );
    // With the material and its image: the same ground varies up close, half as much at 24 m,
    // and not at all from 160 m: the picture is the one without a material, pixel for pixel.
    hf = set_material(&mut world, Some(material));
    let detailed: Vec<Picture> = shots
        .iter()
        .map(|s| settle(&mut r, &world, &hf, s))
        .collect();
    let spread: Vec<f64> = detailed.iter().map(luma_spread).collect();
    println!("with a material: spread {spread:?}");
    save("terrain-detail-top-8m.png", &detailed[0]);
    save("terrain-detail-top-24m.png", &detailed[1]);
    save("terrain-detail-top-160m.png", &detailed[2]);
    assert!(
        spread[0] > 15.0 && spread[0] > 5.0 * plain_spread[0],
        "the image is on the ground at 8 m: {} against {}",
        spread[0],
        plain_spread[0]
    );
    assert!(
        spread[1] > 0.3 * spread[0] && spread[1] < 0.7 * spread[0],
        "half the detail is left at 24 m, where the fade is at its middle: {} against {}",
        spread[1],
        spread[0]
    );
    assert_eq!(
        detailed[2].rgba, plain[2].rgba,
        "no detail is left at 160 m"
    );
    // Up close the mean brightness is the layer's in linear light, where the image modulates
    // it: the image only varies it. (In the picture's encoding the mean of a varied ground is
    // lower than the encoding of its mean, so the two are compared as light.)
    let linear_mean = |p: &Picture| {
        let (w, h) = (p.width as usize, p.height as usize);
        let mut sum = [0.0; 3];
        let mut n = 0.0;
        for y in h / 4..h * 3 / 4 {
            for x in w / 4..w * 3 / 4 {
                let i = (y * w + x) * 4;
                for k in 0..3 {
                    let e = f64::from(p.rgba[i + k]) / 255.0;
                    sum[k] += if e <= 0.04045 {
                        e / 12.92
                    } else {
                        ((e + 0.055) / 1.055).powf(2.4)
                    };
                }
                n += 1.0;
            }
        }
        sum.map(|s| s / n)
    };
    let (a, b) = (linear_mean(&detailed[0]), linear_mean(&plain[0]));
    println!("mean light {a:?} against {b:?}");
    // The image does not brighten the layer (its lightest squares are only what the picture's
    // tone mapping makes of them) and takes little from it: the image is taken relative to
    // its own mean, so the layer keeps its brightness up to that mapping.
    assert!(
        (0..3).all(|k| a[k] <= b[k] * 1.03 && a[k] >= b[k] * 0.75),
        "the layer keeps its brightness: {a:?} against {b:?}"
    );
    // Eye height, to look at: the ground near the eye shows the image; the ground farther
    // than `fade_m` is the flat colour, the picture it is without a material. The row the
    // eye's 30 m reaches in the middle of the picture: every row above it is farther than
    // that all along.
    let eye = Camera {
        position: [0.0, 1.7, 6.0],
        target: [0.0, 0.0, -20.0],
        fov_y_deg: 60.0,
    };
    let shot = request(640, 360, eye);
    let detailed = settle(&mut r, &world, &hf, &shot);
    save("terrain-detail-near.png", &detailed);
    hf = set_material(&mut world, None);
    let eye_plain = settle(&mut r, &world, &hf, &shot);
    let aspect = f64::from(shot.width) / f64::from(shot.height);
    let [_, y] = eye.project([0.0, 0.0, -24.0], aspect).unwrap();
    let row_30m = ((0.5 - y * 0.5) * f64::from(shot.height)) as usize;
    fn row(p: &Picture, y: usize) -> &[u8] {
        let start = y * p.width as usize * 4;
        &p.rgba[start..start + p.width as usize * 4]
    }
    // (The pixels of the far edge of the ground against the sky vary by a level from one
    // frame to the next.)
    let farthest = |a: &[u8], b: &[u8]| {
        a.iter()
            .zip(b)
            .map(|(x, y)| x.abs_diff(*y))
            .max()
            .unwrap_or(0)
    };
    for y in 0..row_30m {
        let d = farthest(row(&detailed, y), row(&eye_plain, y));
        assert!(d <= 2, "the row {y}: {d}");
    }
    let near_spread = luma_spread_rows(&detailed, shot.height as usize - 60..shot.height as usize);
    let plain_spread =
        luma_spread_rows(&eye_plain, shot.height as usize - 60..shot.height as usize);
    println!(
        "eye height: the near rows spread {near_spread}, without a material {plain_spread}; the \
         rows above {row_30m} are the same"
    );
    assert!(
        near_spread > 15.0 && near_spread > 5.0 * plain_spread,
        "the ground at the eye's feet shows the image: {near_spread} against {plain_spread}"
    );
    // Without the material again, every picture is the one it was, to the pixel.
    hf = set_material(&mut world, None);
    for (i, shot) in shots.iter().enumerate() {
        let p = settle(&mut r, &world, &hf, shot);
        assert_eq!(
            p.rgba,
            plain[i].rgba,
            "the picture from {} m",
            [8, 24, 160][i]
        );
    }
}

#[test]
fn a_layer_whose_image_is_missing_is_its_flat_colour_and_said() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, mut hf) = grassland(None);
    let shot = request(
        480,
        270,
        Camera {
            position: [0.0, 8.0, 0.0],
            target: [0.0, 0.0, 0.0],
            fov_y_deg: 15.0,
        },
    );
    let plain = settle(&mut r, &world, &hf, &shot);
    // The image was not handed over: the layer is its flat colour, exactly, and each build
    // says so.
    hf = set_material(
        &mut world,
        Some(TerrainLayerMaterial {
            base: Some("terrain/turf.png".into()),
            ..TerrainLayerMaterial::default()
        }),
    );
    let said = |problems: &[String]| {
        problems
            .iter()
            .any(|p| p.contains("turf.png") && p.contains("flat colour"))
    };
    // Said by the build that finds it and by every build after it, as a picture's does.
    let problems = r.sync(&world, Some(&hf));
    assert!(said(&problems), "{problems:?}");
    let _ = r.render(&shot).unwrap();
    let missing = r.render(&shot).unwrap();
    assert_eq!(missing.rgba, plain.rgba);
    let problems = r.sync(&world, Some(&hf));
    assert!(said(&problems), "the next build: {problems:?}");
    // The file handed over: the next build draws the image and says nothing.
    r.provide_asset("terrain/turf.png", checker_png());
    let detailed = settle(&mut r, &world, &hf, &shot);
    assert_ne!(detailed.rgba, plain.rgba);
    assert!(luma_spread(&detailed) > 5.0 * luma_spread(&plain));
    // A file that is no image: said, and flat.
    r.provide_asset("terrain/turf.png", b"not a png at all".to_vec());
    let problems = r.sync(&world, Some(&hf));
    assert!(
        problems
            .iter()
            .any(|p| p.contains("turf.png") && p.contains("flat colour")),
        "{problems:?}"
    );
    let _ = r.render(&shot).unwrap();
    let broken = r.render(&shot).unwrap();
    assert_eq!(broken.rgba, plain.rgba);
}

/// A dirt lane along x, 4 m wide, lifted 10 cm, `ruts` or none, on flat ground.
fn lane(ruts: Option<RoadRuts>) -> (World, HeightField) {
    let mut world = World::new("lane", 1);
    world.terrain = Some(Terrain {
        size_m: 200.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world.environment.time_of_day_h = 12.0;
    let mut road = Road::new(vec![[-30.0, 0.0], [30.0, 0.0]]);
    road.width_m = 4.0;
    road.lift_m = 0.1;
    road.ends = RoadEnds::Flat;
    road.color = [0.5, 0.4, 0.26];
    road.ruts = ruts;
    world
        .add_entity(EntityDraft {
            components: vec![Component::Road(road)],
            ..EntityDraft::default()
        })
        .unwrap();
    let hf = world.terrain.as_ref().unwrap().build().unwrap();
    (world, hf)
}

#[test]
fn ruts_darken_and_sink_the_wheel_tracks_and_change_nothing_else() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let top = Camera {
        position: [0.0, 20.0, 0.0],
        target: [0.0, 0.0, 0.0],
        fov_y_deg: 40.0,
    };
    let shot = request(480, 270, top);
    let (world, hf) = lane(None);
    let plain = settle(&mut r, &world, &hf, &shot);
    let (world, hf) = lane(Some(RoadRuts {
        depth_m: 0.08,
        width_m: 0.6,
    }));
    let rutted = settle(&mut r, &world, &hf, &shot);
    // Seen from above: the two tracks (a quarter of the width in from each edge, z = -1 and
    // z = 1) are darker than the middle of the lane and than they were; the middle and the
    // ground beside the lane are what they were.
    let (on, middle, beside) = (
        luma_at(&rutted, &top, [0.0, 0.0, 1.0], 1),
        luma_at(&rutted, &top, [0.0, 0.0, 0.0], 2),
        luma_at(&rutted, &top, [0.0, 0.0, 4.0], 2),
    );
    let (on_plain, middle_plain, beside_plain) = (
        luma_at(&plain, &top, [0.0, 0.0, 1.0], 1),
        luma_at(&plain, &top, [0.0, 0.0, 0.0], 2),
        luma_at(&plain, &top, [0.0, 0.0, 4.0], 2),
    );
    println!("ruts: on {on} (was {on_plain}), middle {middle} (was {middle_plain})");
    // The colour is darkened to 0.64 of its light; what the eye sees from above at noon
    // darkens less, by the share of the pixel that is the sheen of the sun overhead.
    assert!(
        on < 0.93 * on_plain,
        "a track is darker than it was: {on} against {on_plain}"
    );
    assert!(
        on < 0.93 * middle,
        "a track is darker than the middle of the lane: {on} against {middle}"
    );
    assert!(
        (middle - middle_plain).abs() < 0.03 * middle_plain
            && (beside - beside_plain).abs() < 0.03 * beside_plain,
        "the middle of the lane and the ground beside it are what they were: {middle} against \
         {middle_plain}, {beside} against {beside_plain}"
    );
    // The whole picture differs only on the tracks: the rows of the lane outside them are
    // the same.
    fn row(p: &Picture, camera: &Camera, z: f64) -> Vec<u8> {
        let aspect = f64::from(p.width) / f64::from(p.height);
        let [_, y] = camera.project([0.0, 0.0, z], aspect).unwrap();
        let py = ((0.5 - y * 0.5) * f64::from(p.height)) as usize;
        let start = py * p.width as usize * 4;
        p.rgba[start..start + p.width as usize * 4].to_vec()
    }
    let farthest = |a: &[u8], b: &[u8]| {
        a.iter()
            .zip(b)
            .map(|(x, y)| x.abs_diff(*y))
            .max()
            .unwrap_or(0)
    };
    for z in [0.0, 1.75, 3.0] {
        let (a, b) = (row(&rutted, &top, z), row(&plain, &top, z));
        assert!(
            farthest(&a, &b) <= 3,
            "the row at z = {z}: {}",
            farthest(&a, &b)
        );
    }
    // A row along a track's centre is darker over its whole length: the lane runs past both
    // edges of the picture.
    let (a, b) = (row(&rutted, &top, 1.0), row(&plain, &top, 1.0));
    let luma_row = |r: &[u8]| -> Vec<f64> {
        r.chunks(4)
            .map(|px| luminance([px[0], px[1], px[2]]))
            .collect()
    };
    let (la, lb) = (luma_row(&a), luma_row(&b));
    let darker = la.iter().zip(&lb).filter(|(x, y)| **x < 0.95 * **y).count();
    assert!(
        darker > la.len() * 9 / 10,
        "{darker} of {} pixels of the row along a track are darker",
        la.len()
    );
    // To look at: the lane from the side, above its edge, with and without ruts.
    let side = Camera {
        position: [6.0, 2.2, 7.0],
        target: [-2.0, 0.0, 0.0],
        fov_y_deg: 50.0,
    };
    let shot = request(640, 360, side);
    let (world, hf) = lane(None);
    save(
        "terrain-detail-ruts-plain.png",
        &settle(&mut r, &world, &hf, &shot),
    );
    let (world, hf) = lane(Some(RoadRuts {
        depth_m: 0.08,
        width_m: 0.6,
    }));
    save(
        "terrain-detail-ruts.png",
        &settle(&mut r, &world, &hf, &shot),
    );
}

/// The dirt lane of [`lane`] with two white lines: the engine's centre line on the middle of
/// the lane and one over the centre of a track (z = 1, where a rut sinks it).
fn marked_lane(ruts: Option<RoadRuts>) -> (World, HeightField) {
    let (mut world, hf) = lane(ruts);
    let id = world.entities().next().unwrap().id;
    world.entity_mut(id).unwrap().road_mut().unwrap().markings = vec![
        RoadMarking::new("centre"),
        RoadMarking {
            kind: "centre".into(),
            offset_m: Some(1.0),
            from_m: None,
            to_m: None,
        },
    ];
    (world, hf)
}

/// The row of the world point `point` in the picture of `camera`, in pixels (a row is as
/// high as it is wide: from the top edge of the picture).
fn row_of(p: &Picture, camera: &Camera, point: [f64; 3]) -> f64 {
    let aspect = f64::from(p.width) / f64::from(p.height);
    let [_, y] = camera.project(point, aspect).expect("the point is in view");
    (0.5 - y * 0.5) * f64::from(p.height)
}

/// The first and the last row (in pixels, as [`row_of`]) of the white line that crosses the
/// column of the world point `at`: the rows within `around` rows of it, in that column, that
/// are more paint than not. The paint is the brightest thing there (the lane is dirt): a row
/// counts from half way between the darkest and the brightest of the column.
fn paint_rows(p: &Picture, camera: &Camera, at: [f64; 3], around: f64) -> (f64, f64) {
    let aspect = f64::from(p.width) / f64::from(p.height);
    let [x, _] = camera.project(at, aspect).expect("the point is in view");
    let px = ((x * 0.5 + 0.5) * f64::from(p.width)) as usize;
    let row = row_of(p, camera, at);
    let mut rows: Vec<(usize, f64)> = Vec::new();
    let (from, to) = (
        (row - around).max(0.0) as usize,
        (row + around).min(f64::from(p.height) - 1.0),
    );
    for yy in from..=to as usize {
        let i = (yy * p.width as usize + px) * 4;
        rows.push((yy, luminance([p.rgba[i], p.rgba[i + 1], p.rgba[i + 2]])));
    }
    let high = rows.iter().map(|r| r.1).fold(0.0, f64::max);
    let low = rows.iter().map(|r| r.1).fold(f64::MAX, f64::min);
    let cut = (high + low) / 2.0;
    let paint: Vec<f64> = rows
        .iter()
        .filter(|r| r.1 > cut)
        .map(|r| r.0 as f64)
        .collect();
    assert!(paint.len() >= 3 && paint.len() < rows.len() / 2, "{rows:?}");
    (*paint.first().unwrap(), *paint.last().unwrap())
}

#[test]
fn paint_follows_the_ruts_it_crosses() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    // Seen from above: the line in a rut is on the sunk surface, as bright as the line on
    // the middle of the lane (the crease of a rut is flat along the road, lit as the lane
    // is) and as it was before the ruts; it is seen, not hidden under its road (the
    // darkened dirt of the track).
    let top = Camera {
        position: [0.0, 10.0, 0.0],
        target: [0.0, 0.0, 0.0],
        fov_y_deg: 40.0,
    };
    let shot = request(640, 360, top);
    let (world, hf) = marked_lane(None);
    let plain = settle(&mut r, &world, &hf, &shot);
    let (world, hf) = marked_lane(Some(RoadRuts {
        depth_m: 0.08,
        width_m: 0.6,
    }));
    let rutted = settle(&mut r, &world, &hf, &shot);
    save("terrain-detail-ruts-markings-top.png", &rutted);
    let middle = luma_at(&rutted, &top, [0.0, 0.1, 0.0], 1);
    let in_rut = luma_at(&rutted, &top, [0.0, 0.02, 1.0], 0);
    let track = luma_at(&rutted, &top, [0.0, 0.02, 1.2], 0);
    let middle_plain = luma_at(&plain, &top, [0.0, 0.1, 0.0], 1);
    let in_rut_plain = luma_at(&plain, &top, [0.0, 0.1, 1.0], 0);
    println!(
        "markings: in a rut {in_rut} (the lane without ruts {in_rut_plain}), on the middle \
         {middle} (without ruts {middle_plain}), the dirt of the track {track}"
    );
    assert!(
        in_rut > 0.9 * middle,
        "the paint in a rut is as bright as on the middle: {in_rut} against {middle}"
    );
    assert!(
        (middle - middle_plain).abs() < 0.05 * middle_plain,
        "the line on the middle is what it was: {middle} against {middle_plain}"
    );
    assert!(
        in_rut > 1.3 * track,
        "the paint in a rut is seen, not hidden under its road: {in_rut} against the \
         dirt of the track {track}"
    );
    // From the side, low over the lane: the lane without ruts carries its line flat, a lift
    // above it. A rut is a groove with a crease on the centre of its track, and the line
    // that crosses it (0.12 m wide, 6 cm either side of the crease; the groove rises 8 cm
    // over the 30 cm from its crease to its edge, so 1.6 cm over half the line) lies in it:
    // its far and its near edge are drawn where the surface is 6 cm from the crease, and
    // between them the paint runs down into the crease and up again. Both edges are a rut's
    // depth less that rise under where the lane without ruts carries them: 12 rows here.
    let side = Camera {
        position: [0.0, 2.2, 5.0],
        target: [0.0, 0.05, 0.0],
        fov_y_deg: 30.0,
    };
    let shot = request(960, 540, side);
    let (world, hf) = marked_lane(None);
    let plain = settle(&mut r, &world, &hf, &shot);
    save("terrain-detail-markings.png", &plain);
    let (world, hf) = marked_lane(Some(RoadRuts {
        depth_m: 0.08,
        width_m: 0.6,
    }));
    let rutted = settle(&mut r, &world, &hf, &shot);
    save("terrain-detail-ruts-markings.png", &rutted);
    let lift = MARKING_LIFT_M;
    let flat = 0.1 + lift;
    let crease = [0.0, 0.1 - 0.08 + lift, 1.0];
    let rise = 0.08 * 0.06 / 0.3;
    let sunk_far = [0.0, 0.1 - 0.08 + rise + lift, 0.94];
    let sunk_near = [0.0, 0.1 - 0.08 + rise + lift, 1.06];
    let (plain_far, plain_near) = ([0.0, flat, 0.94], [0.0, flat, 1.06]);
    let at = [0.0, flat, 1.0];
    let (a_first, a_last) = paint_rows(&plain, &side, at, 40.0);
    let (b_first, b_last) = paint_rows(&rutted, &side, crease, 40.0);
    let (want_a, want_b) = (
        (
            row_of(&plain, &side, plain_far),
            row_of(&plain, &side, plain_near),
        ),
        (
            row_of(&rutted, &side, sunk_far),
            row_of(&rutted, &side, sunk_near),
        ),
    );
    println!(
        "the line in the rut from the side: rows {b_first} to {b_last} (the sunk surface \
         {:.1} to {:.1}, its crease {:.1}); on the lane without ruts rows {a_first} to \
         {a_last} (the lane {:.1} to {:.1})",
        want_b.0,
        want_b.1,
        row_of(&rutted, &side, crease),
        want_a.0,
        want_a.1
    );
    assert!(
        (a_first - want_a.0).abs() <= 1.5 && (a_last - want_a.1).abs() <= 1.5,
        "without ruts the line is on the lane: {a_first} to {a_last} against {:.1} to {:.1}",
        want_a.0,
        want_a.1
    );
    assert!(
        want_b.0 - want_a.0 >= 10.0,
        "a rut's depth is {:.1} rows here",
        want_b.0 - want_a.0
    );
    assert!(
        (b_first - want_b.0).abs() <= 1.5 && (b_last - want_b.1).abs() <= 1.5,
        "in the rut the line is on the sunk surface: {b_first} to {b_last} against {:.1} to \
         {:.1} (on the lane without ruts it would be {:.1} to {:.1})",
        want_b.0,
        want_b.1,
        want_a.0,
        want_a.1
    );
    // The line on the middle of the lane, seen from the side, is where it was.
    let m = [0.0, flat, 0.0];
    let (a, b) = (
        paint_rows(&plain, &side, m, 40.0),
        paint_rows(&rutted, &side, m, 40.0),
    );
    assert!(
        (a.0 - b.0).abs() <= 1.0 && (a.1 - b.1).abs() <= 1.0,
        "{a:?} against {b:?}"
    );
}
