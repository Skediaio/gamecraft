//! Tests on a real GPU. They skip with one printed line when `headless_gpu()` finds no
//! adapter, and fail instead when `GAMECRAFT_REQUIRE_GPU=1`.
//!
//! `pictures_of_a_valley_and_a_walker` writes `out/render-valley.png` and
//! `out/render-walker.png`, `a_night_valley_is_lit_where_the_lights_are_on` writes
//! `out/render-night.png`, at the workspace root for a person (or agent) to look at. The combat
//! tests write `out/skirmish-fight.png` (the skirmish world mid-fight: two tracers in the air,
//! one impact, one enemy down) and `out/lantern-night.png` (the Lantern world at night with
//! three of five beacons lit). `a_street_view_on_a_sloped_road_shows_only_asphalt_ahead`
//! writes `out/render-roads.png`: eye height on a road climbing a slope, crossed by others.
//! `a_road_s_material_changes_its_picture_and_without_one_it_is_the_picture_it_was` writes
//! `out/render-road-material.png`: the same road striped by its image, its tracks worn.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions. Picture statistics are not part of the
// deterministic core, so the platform's powers are fine.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_math::Rng;
use gamecraft_render::{
    Camera, Effects, Impact, Picture, PictureRequest, Quality, Tracer, TracerLook, WorldRenderer,
    encode_png, headless_gpu,
};
use gamecraft_world::{
    Character, Component, EntityDraft, HeightField, Light, Plant, Road, RoadEnds, RoadMaterial,
    RoadWear, Shape, ShapeKind, Terrain, TerrainSource, World,
};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// One test at a time on the GPU: renderers are large and stills share the device.
static SERIAL: Mutex<()> = Mutex::new(());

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

fn renderer() -> Option<(MutexGuard<'static, ()>, WorldRenderer)> {
    let (guard, device, queue) = gpu()?;
    Some((guard, WorldRenderer::new(device, queue)))
}

fn valley(time_of_day_h: f64, cell_m: f64) -> (World, HeightField) {
    let mut world = World::new("valley", 11);
    let terrain = Terrain {
        size_m: 512.0,
        cell_m,
        source: TerrainSource::Noise {
            seed: 11,
            relief_m: 70.0,
            feature_m: 220.0,
            octaves: 5,
            roughness: 0.5,
        },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = time_of_day_h;
    (world, hf)
}

fn flat(size_m: f64) -> (World, HeightField) {
    let mut world = World::new("flat", 1);
    let terrain = Terrain {
        size_m,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 12.0;
    (world, hf)
}

fn shape(kind: ShapeKind, size: [f64; 3], color: [f32; 3]) -> Component {
    Component::Shape(Shape {
        visible: true,
        kind,
        size,
        color,
        solid: true,
        ..Shape::default()
    })
}

fn add(world: &mut World, position: [f64; 3], yaw: f64, component: Component) {
    world
        .add_entity(EntityDraft {
            position,
            rotation_y_deg: yaw,
            components: vec![component],
            ..EntityDraft::default()
        })
        .unwrap();
}

fn plant(species: &str, seed: u64) -> Component {
    Component::Plant(Plant {
        species: species.to_string(),
        seed,
        growth: 1.0,
        leaf_density_per_m: None,
        felled: None,
    })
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

/// Mean (r, g, b) of rows `rows` of a picture, 0 to 255.
fn mean_rgb(p: &Picture, rows: std::ops::Range<u32>) -> [f64; 3] {
    let row_bytes = p.width as usize * 4;
    let mut sum = [0.0; 3];
    let mut n = 0.0;
    for row in rows {
        let start = row as usize * row_bytes;
        for px in p.rgba[start..start + row_bytes].as_chunks::<4>().0.iter() {
            for k in 0..3 {
                sum[k] += f64::from(px[k]);
            }
            n += 1.0;
        }
    }
    sum.map(|s| s / n)
}

fn luminance(rgb: [f64; 3]) -> f64 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

/// Writes a picture to `out/` at the workspace root, or to `GAMECRAFT_OUT_DIR` when set (a
/// test binary built on another machine).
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
fn a_valley_at_noon_has_sky_above_and_land_below() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (world, hf) = valley(12.0, 4.0);
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    let camera = Camera::framing(&world, Some(&hf), 16.0 / 9.0);
    let p = r.render(&request(480, 270, camera)).unwrap();
    assert!(p.problems.is_empty());
    assert!(p.stats.triangles > 0 && p.stats.draws > 0, "{:?}", p.stats);
    let top = mean_rgb(&p, 0..6);
    let bottom = mean_rgb(&p, 264..270);
    println!("top {top:?}, bottom {bottom:?}, stats {:?}", p.stats);
    assert!(
        top[2] > top[0],
        "the top rows are sky, blue above red: {top:?}"
    );
    assert!(
        !(bottom[2] > bottom[0] && bottom[2] > bottom[1]),
        "the bottom rows are land, not sky: {bottom:?}"
    );
    let lum: Vec<f64> = p
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|px| luminance([px[0], px[1], px[2]].map(f64::from)))
        .collect();
    let mean = lum.iter().sum::<f64>() / lum.len() as f64;
    let var = lum.iter().map(|l| (l - mean).powi(2)).sum::<f64>() / lum.len() as f64;
    assert!(
        var.sqrt() > 2.0,
        "the picture is not uniform: sd {}",
        var.sqrt()
    );
}

#[test]
fn a_large_red_box_in_the_middle_is_red() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = flat(64.0);
    add(
        &mut world,
        [0.0, 0.0, 0.0],
        20.0,
        shape(ShapeKind::Box, [4.0, 4.0, 4.0], [1.0, 0.0, 0.0]),
    );
    assert!(r.sync(&world, Some(&hf)).is_empty());
    let camera = Camera {
        position: [0.0, 3.0, 12.0],
        target: [0.0, 2.0, 0.0],
        fov_y_deg: 50.0,
    };
    let p = r.render(&request(320, 240, camera)).unwrap();
    let (w, h) = (p.width as usize, p.height as usize);
    let mut sum = [0.0; 3];
    for y in h / 2 - 5..h / 2 + 5 {
        for x in w / 2 - 5..w / 2 + 5 {
            let i = (y * w + x) * 4;
            for k in 0..3 {
                sum[k] += f64::from(p.rgba[i + k]);
            }
        }
    }
    println!("centre {sum:?}");
    assert!(
        sum[0] > 1.5 * sum[1] && sum[0] > 1.5 * sum[2],
        "the centre is red-dominant: {sum:?}"
    );
}

#[test]
fn midnight_is_much_darker_than_noon() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let mut means = Vec::new();
    for hour in [12.0, 0.0] {
        let (world, hf) = valley(hour, 4.0);
        r.sync(&world, Some(&hf));
        let p = r
            .render(&request(
                320,
                180,
                Camera::framing(&world, Some(&hf), 16.0 / 9.0),
            ))
            .unwrap();
        means.push(luminance(mean_rgb(&p, 0..p.height)));
    }
    println!("noon {}, midnight {}", means[0], means[1]);
    assert!(means[1] < 0.5 * means[0], "{means:?}");
    assert!(means[1] > 0.0 || means[0] > 0.0);
}

/// A dark box (an albedo of 3 %) in direct sun: one stop less exposure makes its lit face
/// measurably darker, through a picture's own exposure and through the world's setting (the
/// window's path), which agree; a picture with its own leaves the world's exposure for the
/// next one. Writes `out/exposure-box-before.png` (the automatic exposure) and
/// `out/exposure-box-after.png` (one stop less) for a person to look at.
#[test]
fn a_lower_exposure_darkens_a_dark_box_in_the_sun() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = flat(64.0);
    // A clear noon: the sun out of the south, on the face of the box the camera looks at.
    world.environment.cloud_cover = 0.0;
    add(
        &mut world,
        [0.0, 0.0, 0.0],
        0.0,
        shape(ShapeKind::Box, [2.0, 2.0, 2.0], [0.03, 0.03, 0.03]),
    );
    assert!(r.sync(&world, Some(&hf)).is_empty());
    let camera = Camera {
        position: [0.0, 3.0, 5.0],
        target: [0.0, 1.0, 0.0],
        fov_y_deg: 40.0,
    };
    let face = [0.0, 1.0, 1.0];
    let plain = request(320, 180, camera);
    let automatic = r.render(&plain).unwrap();
    save("exposure-box-before.png", &automatic);
    let mut own = request(320, 180, camera);
    own.exposure = Some(-1.0);
    let darker = r.render(&own).unwrap();
    save("exposure-box-after.png", &darker);
    // No sync in between: the world's exposure must be back on its own.
    let restored = r.render(&plain).unwrap();
    // The same stop through the world's setting.
    world.environment.exposure = -1.0;
    assert!(r.sync(&world, Some(&hf)).is_empty());
    let by_world = r.render(&plain).unwrap();

    let (a, b, c, d) = (
        luminance_at(&automatic, &camera, face, 6),
        luminance_at(&darker, &camera, face, 6),
        luminance_at(&by_world, &camera, face, 6),
        luminance_at(&restored, &camera, face, 6),
    );
    println!(
        "the lit face of a 3 % box: automatic {a}, one stop less {b}, by the world {c}, after \
         a picture of its own {d}"
    );
    assert!(
        a > 15.0,
        "the lit face of a dark box is dark grey, not black: {a}"
    );
    assert!(
        b < a - 6.0,
        "one stop less exposure is measurably darker: {a} -> {b}"
    );
    assert!(
        (b - c).abs() < 1.0,
        "the picture's own exposure and the world's agree: {b} / {c}"
    );
    assert!(
        (a - d).abs() < 1.0,
        "a picture with its own exposure leaves the world's for the next: {a} / {d}"
    );
}

/// Bounding box (x0, y0, x1, y1) and count of the pixels whose channels differ by more than
/// `threshold`.
fn difference(a: &Picture, b: &Picture, threshold: u8) -> Option<([usize; 4], usize)> {
    let w = a.width as usize;
    let mut bbox = [usize::MAX, usize::MAX, 0, 0];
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
                bbox[0].min(x),
                bbox[1].min(y),
                bbox[2].max(x),
                bbox[3].max(y),
            ];
            count += 1;
        }
    }
    (count > 0).then_some((bbox, count))
}

#[test]
fn a_tree_renders_in_a_compact_region_and_an_unknown_species_is_a_problem() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = flat(128.0);
    let camera = Camera {
        position: [0.0, 8.0, 45.0],
        target: [0.0, 8.0, 0.0],
        fov_y_deg: 60.0,
    };
    let req = request(320, 240, camera);
    r.sync(&world, Some(&hf));
    let without = r.render(&req).unwrap();
    add(&mut world, [0.0, 0.0, 0.0], 0.0, plant("quercus-robur", 3));
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    let with = r.render(&req).unwrap();
    assert!(with.stats.triangles > without.stats.triangles);
    let (bbox, count) = difference(&without, &with, 24).expect("the tree changes the picture");
    let area = (bbox[2] - bbox[0] + 1) * (bbox[3] - bbox[1] + 1);
    println!("tree: {count} pixels differ in {bbox:?}");
    assert!(count > 1000, "the tree covers a good patch: {count}");
    assert!(
        area < (320 * 240) * 3 / 4,
        "the difference is compact, not the whole picture: {bbox:?}"
    );

    add(&mut world, [10.0, 0.0, 0.0], 0.0, plant("quercus-robr", 3));
    let problems = r.sync(&world, Some(&hf));
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("quercus-robr") && problems[0].contains("\"quercus-robur\""));
    assert!(problems[0].contains("Entity 2"), "{}", problems[0]);
    let p = r.render(&req).unwrap();
    assert_eq!(p.problems, problems);
}

#[test]
fn a_second_sync_leaves_no_stale_items() {
    let Some((gpu, mut r)) = renderer() else {
        return;
    };
    let (mut busy, hf) = flat(64.0);
    for (i, color) in [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]]
        .into_iter()
        .enumerate()
    {
        add(
            &mut busy,
            [i as f64 * 3.0, 0.0, 0.0],
            0.0,
            shape(ShapeKind::Box, [1.0, 1.0, 1.0], color),
        );
    }
    add(
        &mut busy,
        [0.0, 0.0, 5.0],
        0.0,
        shape(ShapeKind::Sphere, [1.0; 3], [0.0, 1.0, 0.0]),
    );
    add(
        &mut busy,
        [5.0, 0.0, 5.0],
        0.0,
        Component::Character(Character::default()),
    );
    add(&mut busy, [-5.0, 0.0, 5.0], 0.0, plant("betula-pendula", 1));
    let (mut quiet, _) = flat(64.0);
    add(
        &mut quiet,
        [0.0, 0.0, 0.0],
        0.0,
        shape(ShapeKind::Cylinder, [1.0, 2.0, 1.0], [0.5, 0.5, 0.5]),
    );

    assert_eq!(r.item_count(), 0);
    r.sync(&busy, Some(&hf));
    // One terrain chunk, the apron, red boxes, the blue box, the sphere, the character, the
    // birch, the far level of the cell the shapes are in (one item, three colours) and the
    // far level of its block, and since the far levels merge a cell's plants
    // (`decisions.md`, 2026-12-07) the birch's merged meshes there: two items more.
    assert_eq!(r.item_count(), 11);
    r.sync(&quiet, Some(&hf));
    // One terrain chunk, the apron, the cylinder, the far level of its cell and that of its
    // block.
    assert_eq!(r.item_count(), 5);
    r.sync(&busy, Some(&hf));
    assert_eq!(r.item_count(), 11);
    // An unchanged world is not rebuilt; an environment change is no rebuild either.
    busy.environment.time_of_day_h = 18.0;
    r.sync(&busy, Some(&hf));
    assert_eq!(r.item_count(), 11);
    r.sync(&World::new("nothing", 0), None);
    assert_eq!(r.item_count(), 0);
    drop(gpu);
}

#[test]
fn pictures_of_a_valley_and_a_walker() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = valley(16.0, 2.0);
    let ground = |x: f64, z: f64| hf.height_at(x, z).unwrap();
    let mut rng = Rng::new(2026);
    let species = ["quercus-robur", "betula-pendula", "pinus-sylvestris"];
    for i in 0..40 {
        let (x, z) = (rng.range(-110.0, 110.0), rng.range(-110.0, 110.0));
        let seed = rng.below(3);
        let yaw = rng.range(0.0, 360.0);
        add(
            &mut world,
            [x, ground(x, z), z],
            yaw,
            plant(species[i % species.len()], seed),
        );
    }
    let walker = [12.0, 0.0, 40.0];
    let boxes = [
        ([4.0, 22.0], [0.8, 0.1, 0.05], [2.0, 2.0, 2.0]),
        ([22.0, 26.0], [0.05, 0.2, 0.8], [1.5, 3.0, 1.5]),
        ([0.0, 34.0], [0.9, 0.75, 0.1], [3.0, 1.0, 3.0]),
        ([26.0, 38.0], [0.9, 0.9, 0.9], [1.0, 1.0, 1.0]),
    ];
    for ([x, z], color, size) in boxes {
        add(
            &mut world,
            [x, ground(x, z), z],
            15.0,
            shape(ShapeKind::Box, size, color),
        );
    }
    let at = [walker[0], ground(walker[0], walker[2]), walker[2]];
    add(
        &mut world,
        at,
        20.0,
        Component::Character(Character::default()),
    );

    let start = std::time::Instant::now();
    let problems = r.sync(&world, Some(&hf));
    println!("sync: {:?}, problems {problems:?}", start.elapsed());
    assert!(problems.is_empty(), "{problems:?}");

    let framing = Camera::framing(&world, Some(&hf), 16.0 / 9.0);
    let p = r.render(&request(1280, 720, framing)).unwrap();
    println!("valley: {:?}", p.stats);
    save("render-valley.png", &p);

    let character = world.entities().find(|e| e.character().is_some()).unwrap();
    let third = Camera::third_person(character, 7.0);
    let p = r.render(&request(1280, 720, third)).unwrap();
    println!("walker: {:?}", p.stats);
    save("render-walker.png", &p);
}

/// Mean luminance (0 to 255) of the `half`-pixel square round the pixel where `point` appears.
fn luminance_at(p: &Picture, camera: &Camera, point: [f64; 3], half: i64) -> f64 {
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
            sum += luminance([p.rgba[i], p.rgba[i + 1], p.rgba[i + 2]].map(f64::from));
            n += 1.0;
        }
    }
    sum / n
}

#[test]
fn a_night_valley_is_lit_where_the_lights_are_on() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let mut world = World::new("night valley", 3);
    let terrain = Terrain {
        size_m: 160.0,
        cell_m: 2.0,
        source: TerrainSource::Noise {
            seed: 3,
            relief_m: 8.0,
            feature_m: 120.0,
            octaves: 4,
            roughness: 0.5,
        },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 0.0;
    let ground = |x: f64, z: f64| [x, hf.height_at(x, z).unwrap(), z];
    // Three lantern posts: west and east on, the middle one off.
    let posts = [(-20.0, true), (0.0, false), (20.0, true)];
    for (x, on) in posts {
        world
            .add_entity(EntityDraft {
                position: ground(x, 0.0),
                components: vec![
                    shape(ShapeKind::Cylinder, [0.3, 2.5, 0.3], [0.3, 0.3, 0.3]),
                    Component::Light(Light {
                        color: [1.0, 0.8, 0.55],
                        intensity_cd: 150.0,
                        range_m: 9.0,
                        on,

                        ..Light::default()
                    }),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    let camera = Camera {
        position: [0.0, ground(0.0, 30.0)[1] + 22.0, 30.0],
        target: ground(0.0, 0.0),
        fov_y_deg: 70.0,
    };
    let p = r.render(&request(960, 540, camera)).unwrap();
    save("render-night.png", &p);
    let spot = |x: f64| luminance_at(&p, &camera, ground(x, 2.0), 4);
    let (west, middle, east) = (spot(-20.0), spot(0.0), spot(20.0));
    let dark = luminance_at(&p, &camera, ground(0.0, -12.0), 4);
    println!("west {west:.1}, middle {middle:.1}, east {east:.1}, dark {dark:.1}");
    for (name, lit) in [("west", west), ("east", east)] {
        assert!(
            lit > 3.0 * dark + 10.0,
            "the {name} light's spot ({lit:.1}) is much brighter than the dark ground ({dark:.1})"
        );
    }
    assert!(
        middle < 1.5 * dark + 6.0,
        "the switched-off light leaves its spot dark: {middle:.1} against {dark:.1}"
    );
}

/// Draws `frames` live frames into a new texture of `format` and reads it back as RGBA.
fn draw_into(
    r: &mut WorldRenderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    format: wgpu::TextureFormat,
    camera: &Camera,
    (width, height): (u32, u32),
    frames: u32,
) -> Vec<u8> {
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("test target"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    for frame in 0..frames {
        let mut encoder = device.create_command_encoder(&Default::default());
        r.draw(camera, f64::from(frame) / 60.0, &view, &mut encoder)
            .unwrap();
        queue.submit([encoder.finish()]);
    }
    let row = width * 4;
    assert_eq!(row % wgpu::COPY_BYTES_PER_ROW_ALIGNMENT, 0);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("test readback"),
        size: u64::from(row * height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| ());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let mut rgba = buffer.slice(..).get_mapped_range().unwrap().to_vec();
    if matches!(
        format,
        wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
    ) {
        for px in rgba.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
    }
    rgba
}

#[test]
fn live_frames_look_the_same_in_an_srgb_and_a_plain_target() {
    let Some((guard, device, queue)) = gpu() else {
        return;
    };
    let mut r = WorldRenderer::new(device.clone(), queue.clone());
    r.set_quality(Quality::Low);
    let (mut world, hf) = flat(64.0);
    add(
        &mut world,
        [0.0, 0.0, 0.0],
        20.0,
        shape(ShapeKind::Box, [4.0, 4.0, 4.0], [1.0, 0.0, 0.0]),
    );
    assert!(r.sync(&world, Some(&hf)).is_empty());
    let camera = Camera {
        position: [0.0, 3.0, 12.0],
        target: [0.0, 2.0, 0.0],
        fov_y_deg: 50.0,
    };
    let size = (320, 192);
    r.resize(size.0, size.1);
    let mut pictures = Vec::new();
    for format in [
        wgpu::TextureFormat::Rgba8UnormSrgb,
        wgpu::TextureFormat::Bgra8Unorm,
    ] {
        let rgba = draw_into(&mut r, &device, &queue, format, &camera, size, 8);
        pictures.push(Picture {
            width: size.0,
            height: size.1,
            rgba,
            stats: Default::default(),
            problems: Vec::new(),
        });
    }
    save("render-live.png", &pictures[0]);
    let means: Vec<f64> = pictures
        .iter()
        .map(|p| luminance(mean_rgb(p, 0..p.height)))
        .collect();
    println!("means {means:?}");
    assert!(means[0] > 20.0, "the live frame is not black: {means:?}");
    assert!(
        (means[0] - means[1]).abs() < 4.0,
        "an sRGB and a plain target get the same picture: {means:?}"
    );
    let p = &pictures[1];
    let mut centre = [0.0; 3];
    for y in 90..102 {
        for x in 150..170 {
            let i = (y * p.width as usize + x) * 4;
            for k in 0..3 {
                centre[k] += f64::from(p.rgba[i + k]);
            }
        }
    }
    assert!(
        centre[0] > 1.5 * centre[1] && centre[0] > 1.5 * centre[2],
        "the box is red: {centre:?}"
    );
    // A size the renderer refuses to draw is an error, not a panic.
    let bad = Camera {
        fov_y_deg: f64::NAN,
        ..camera
    };
    let view = device
        .create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 16,
                height: 16,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    assert!(r.draw(&bad, 0.0, &view, &mut encoder).is_err());
    drop(guard);
}

#[test]
fn a_walking_character_moves_without_a_rebuild() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = flat(64.0);
    add(
        &mut world,
        [0.0, 0.0, 0.0],
        0.0,
        Component::Character(Character::default()),
    );
    add(
        &mut world,
        [5.0, 0.0, 0.0],
        0.0,
        shape(ShapeKind::Box, [1.0; 3], [0.5; 3]),
    );
    r.sync(&world, Some(&hf));
    let rebuilds = r.rebuild_count();
    let items = r.item_count();
    let walker = world.entities().next().unwrap().id;
    for step in 1..=10 {
        let e = world.entity_mut(walker).unwrap();
        e.position = [0.0, 0.0, -0.1 * f64::from(step)];
        e.rotation_y_deg = f64::from(step);
        e.set_component(Component::Light(Light::default()));
        r.sync(&world, Some(&hf));
    }
    assert_eq!(
        r.rebuild_count(),
        rebuilds,
        "moving and lighting is no rebuild"
    );
    assert_eq!(r.item_count(), items);
    // A first-person view leaves its own body out, and back in, without a rebuild either.
    let camera = Camera {
        position: [0.0, 1.0, 6.0],
        target: [0.0, 1.0, -1.0],
        fov_y_deg: 50.0,
    };
    let seen = r.render(&request(160, 90, camera)).unwrap();
    r.set_hidden_character(Some(walker));
    r.sync(&world, Some(&hf));
    let hidden = r.render(&request(160, 90, camera)).unwrap();
    assert!(
        difference(&seen, &hidden, 24).is_some(),
        "the hidden character is gone from the picture"
    );
    r.set_hidden_character(None);
    r.sync(&world, Some(&hf));
    let back = r.render(&request(160, 90, camera)).unwrap();
    assert!(difference(&seen, &back, 24).is_none(), "and back");
    assert_eq!(r.rebuild_count(), rebuilds);
    let block = world.entities().nth(1).unwrap().id;
    world.entity_mut(block).unwrap().position = [6.0, 0.0, 0.0];
    r.sync(&world, Some(&hf));
    assert_eq!(r.rebuild_count(), rebuilds + 1, "a moved box is rebuilt");
}

// ---- combat ----

fn orange_at(p: &Picture, camera: &Camera, point: [f64; 3]) -> bool {
    let aspect = f64::from(p.width) / f64::from(p.height);
    let Some([x, y]) = camera.project(point, aspect) else {
        return false;
    };
    let px = ((x * 0.5 + 0.5) * f64::from(p.width)) as i64;
    let py = ((0.5 - y * 0.5) * f64::from(p.height)) as i64;
    let mut hits = 0;
    for yy in py - 2..=py + 2 {
        for xx in px - 2..=px + 2 {
            let (xx, yy) = (
                xx.clamp(0, i64::from(p.width) - 1),
                yy.clamp(0, i64::from(p.height) - 1),
            );
            let i = (yy as usize * p.width as usize + xx as usize) * 4;
            let [r, g, b] = [p.rgba[i], p.rgba[i + 1], p.rgba[i + 2]].map(f64::from);
            if r > 1.25 * g && r > 1.8 * b && r > 100.0 {
                hits += 1;
            }
        }
    }
    hits >= 8
}

#[test]
fn tracers_and_puffs_are_drawn_and_cleared() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = flat(80.0);
    world.environment.time_of_day_h = 14.0;
    add(
        &mut world,
        [0.0, 0.0, -30.0],
        0.0,
        shape(ShapeKind::Box, [20.0, 8.0, 1.0], [0.5, 0.5, 0.5]),
    );
    r.sync(&world, Some(&hf));
    let camera = Camera {
        position: [12.0, 2.0, 8.0],
        target: [0.0, 1.5, -10.0],
        fov_y_deg: 60.0,
    };
    let req = request(640, 360, camera);
    let plain = r.render(&req).unwrap();
    r.set_effects(&Effects {
        tracers: vec![Tracer {
            from: [-3.0, 1.5, 5.0],
            to: [-3.0, 1.5, -15.0],
            age_s: 0.1,
            look: TracerLook::DEFAULT,
        }],
        impacts: vec![Impact {
            point: [3.0, 2.0, -29.5],
            normal: [0.0, 0.0, 1.0],
            age_s: 0.12,
        }],
        ..Effects::default()
    });
    let with = r.render(&req).unwrap();
    let (bbox, count) = difference(&plain, &with, 12).expect("the effects change the picture");
    println!("effects: {count} pixels differ, {bbox:?}");
    let aspect = 640.0 / 360.0;
    let [tx, ty] = camera.project([-3.0, 1.5, -5.0], aspect).unwrap();
    let (tpx, tpy) = (
        ((tx * 0.5 + 0.5) * 640.0) as usize,
        ((0.5 - ty * 0.5) * 360.0) as usize,
    );
    let lum_at = |p: &Picture, x: usize, y: usize| {
        let i = (y * 640 + x) * 4;
        luminance([p.rgba[i], p.rgba[i + 1], p.rgba[i + 2]].map(f64::from))
    };
    assert!(
        lum_at(&with, tpx, tpy) > lum_at(&plain, tpx, tpy) + 40.0,
        "the tracer is bright against what it crosses"
    );
    // The puff alone: the picture with and without the impact differs round the point hit.
    let tracers_only = {
        r.set_effects(&Effects {
            tracers: vec![Tracer {
                from: [-3.0, 1.5, 5.0],
                to: [-3.0, 1.5, -15.0],
                age_s: 0.1,
                look: TracerLook::DEFAULT,
            }],
            impacts: Vec::new(),
            ..Effects::default()
        });
        r.render(&req).unwrap()
    };
    let [ix, iy] = camera.project([3.0, 2.0, -29.5], aspect).unwrap();
    let (ipx, ipy) = (
        ((ix * 0.5 + 0.5) * 640.0) as usize,
        ((0.5 - iy * 0.5) * 360.0) as usize,
    );
    let (bbox, count) = difference(&tracers_only, &with, 20).expect("the puff is drawn");
    println!("puff: {count} pixels differ, {bbox:?}, at ({ipx}, {ipy})");
    assert!(
        (bbox[0]..=bbox[2]).contains(&ipx) && (bbox[1]..=bbox[3]).contains(&ipy) && count > 30,
        "the impact shows where it hit"
    );
    // An impact that is over draws nothing, and clearing the effects restores the picture.
    r.set_effects(&Effects::default());
    let cleared = r.render(&req).unwrap();
    assert_eq!(difference(&plain, &cleared, 2), None);
}

#[test]
fn a_downed_character_lies_on_its_side() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = flat(60.0);
    world.environment.time_of_day_h = 13.0;
    add(
        &mut world,
        [0.0, 0.0, 0.0],
        0.0,
        Component::Character(Character::default()),
    );
    let id = world.entities().next().unwrap().id;
    // Seen from the south, the character faces away from the camera, up the picture.
    let camera = Camera {
        position: [0.0, 1.2, 7.0],
        target: [-0.5, 0.9, 0.0],
        fov_y_deg: 50.0,
    };
    let standing_head = [0.0, 1.6, 0.0];
    let lying_body = [-1.0, 0.3, 0.0];
    r.sync(&world, Some(&hf));
    let up = r.render(&request(640, 360, camera)).unwrap();
    save("combat-standing.png", &up);
    assert!(orange_at(&up, &camera, standing_head), "it stands");
    assert!(!orange_at(&up, &camera, lying_body));
    world
        .entity_mut(id)
        .unwrap()
        .set_component(Component::Health(gamecraft_world::Health {
            max: 100.0,
            current: 0.0,
            armor: 0.0,
            blood_volume_ml: None,
            bleed_down_share: None,
            incapacitation: None,
        }));
    let rebuilds = r.rebuild_count();
    r.sync(&world, Some(&hf));
    assert_eq!(
        rebuilds,
        r.rebuild_count(),
        "going down moves the instance, no rebuild"
    );
    let down = r.render(&request(640, 360, camera)).unwrap();
    save("combat-down.png", &down);
    assert!(
        !orange_at(&down, &camera, standing_head),
        "it no longer stands"
    );
    assert!(
        orange_at(&down, &camera, lying_body),
        "it lies to the left, low"
    );
}

fn id_of(world: &World, name: &str) -> gamecraft_world::EntityId {
    world.entities().find(|e| e.name == name).unwrap().id
}

fn example(name: &str) -> World {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples")
        .join(name)
        .join("world.gamecraft");
    World::from_json(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn the_skirmish_mid_fight_and_the_lantern_at_night() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    // ---- the skirmish ----
    let mut world = example("skirmish");
    let hf = world.terrain.as_ref().unwrap().build().unwrap();
    let ground = |x: f64, z: f64| hf.height_at(x, z).unwrap();
    // Stage the fight round the wall line (z 48): the rifleman behind it, two enemies in front.
    let stage = |world: &mut World, name: &str, x: f64, z: f64, yaw: f64| {
        let e = world.entity_mut(id_of(world, name)).unwrap();
        e.position = [x, ground(x, z), z];
        e.rotation_y_deg = yaw;
    };
    stage(&mut world, "Player", -6.0, 55.0, 0.0);
    stage(&mut world, "Patrol Alpha", -3.0, 34.0, 180.0);
    stage(&mut world, "Patrol Bravo", 5.5, 38.0, 150.0);
    let bravo = id_of(&world, "Patrol Bravo");
    world
        .entity_mut(bravo)
        .unwrap()
        .health_mut()
        .unwrap()
        .current = 0.0;
    // The village's crates come from the project's pack, as a host hands them over.
    let crate_glb = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/skirmish/project/assets/models/crate.glb");
    r.provide_asset("models/crate.glb", std::fs::read(crate_glb).unwrap());
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    let g = ground(-4.0, 40.0);
    // The top of the wall at x = -4.5: where the enemy's shot lands.
    let top = ground(-4.5, 48.0) + 1.4;
    // Muzzle and chest heights above the ground at the point.
    let at = |x: f64, z: f64, h: f64| [x, ground(x, z) + h, z];
    r.set_effects(&Effects {
        tracers: vec![
            // The rifleman's shot, going up the picture at the standing enemy.
            Tracer {
                from: at(-6.0, 53.5, 1.45),
                to: at(-3.1, 36.0, 1.4),
                age_s: 0.03,
                look: TracerLook::DEFAULT,
            },
            // The enemy's answer, coming down on the wall.
            Tracer {
                from: at(-3.4, 37.0, 1.6),
                to: [-4.5, top, 47.9],
                age_s: 0.05,
                look: TracerLook::DEFAULT,
            },
        ],
        impacts: vec![Impact {
            point: [-4.5, top, 47.9],
            normal: [0.0, 1.0, 0.0],
            age_s: 0.12,
        }],
        ..Effects::default()
    });
    let camera = Camera {
        position: [3.5, ground(3.5, 64.0) + 4.0, 64.0],
        target: [-3.0, g + 0.8, 40.0],
        fov_y_deg: 42.0,
    };
    let p = r.render(&request(1280, 720, camera)).unwrap();
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    save("skirmish-fight.png", &p);

    // ---- the lantern at night, three of five beacons lit ----
    let mut world = example("lantern");
    let lit = ["Beacon Meadow", "Beacon Pines", "Beacon Ridge"];
    for name in lit {
        let id = id_of(&world, name);
        let e = world.entity_mut(id).unwrap();
        let mut light = e.light().unwrap().clone();
        light.on = true;
        e.set_component(Component::Light(light));
    }
    let hf = world.terrain.as_ref().unwrap().build().unwrap();
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    r.set_effects(&Effects::default());
    // From the east and high up, the lit beacons of the west side are three pools in the dark.
    let camera = Camera {
        position: [125.0, 55.0, 20.0],
        target: [-20.0, -5.0, -10.0],
        fov_y_deg: 75.0,
    };
    let p = r.render(&request(1280, 720, camera)).unwrap();
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    save("lantern-night.png", &p);
    assert!(luminance(mean_rgb(&p, 0..p.height)) < 90.0, "it is night");
}

/// Mean (r, g, b) of a square of `half` pixels round where `point` is seen.
fn rgb_at(p: &Picture, camera: &Camera, point: [f64; 3], half: i64) -> [f64; 3] {
    let aspect = f64::from(p.width) / f64::from(p.height);
    let [x, y] = camera.project(point, aspect).expect("the point is in view");
    let px = ((x * 0.5 + 0.5) * f64::from(p.width)) as i64;
    let py = ((0.5 - y * 0.5) * f64::from(p.height)) as i64;
    let mut sum = [0.0; 3];
    let mut n = 0.0;
    for yy in py - half..=py + half {
        for xx in px - half..=px + half {
            let i = (yy as usize * p.width as usize + xx as usize) * 4;
            for k in 0..3 {
                sum[k] += f64::from(p.rgba[i + k]);
            }
            n += 1.0;
        }
    }
    sum.map(|s| s / n)
}

#[test]
fn painted_layers_are_drawn_in_their_colours() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, _) = flat(64.0);
    let terrain = world.terrain.as_mut().unwrap();
    terrain.layers = vec![
        gamecraft_world::TerrainLayer {
            name: "grass".into(),
            color: [0.05, 0.25, 0.05],
            roughness: 0.9,
            material: None,
            made_of: None,
        },
        gamecraft_world::TerrainLayer {
            name: "paint".into(),
            color: [0.6, 0.05, 0.05],
            roughness: 0.9,
            material: None,
            made_of: None,
        },
    ]
    .into();
    terrain.edits = vec![gamecraft_world::TerrainEdit::Paint {
        layer: "paint".into(),
        center: [0.0, 0.0],
        radius_m: 8.0,
        strength: 1.0,
        falloff: 0.2,
    }]
    .into();
    let hf = world.terrain.as_ref().unwrap().build().unwrap();
    assert!(r.sync(&world, Some(&hf)).is_empty());
    let camera = Camera {
        position: [0.0, 30.0, 20.0],
        target: [0.0, 0.0, 0.0],
        fov_y_deg: 50.0,
    };
    let p = r.render(&request(480, 320, camera)).unwrap();
    save("render-painted.png", &p);
    let painted = rgb_at(&p, &camera, [0.0, 0.0, 0.0], 4);
    let grass = rgb_at(&p, &camera, [16.0, 0.0, 0.0], 4);
    println!("painted {painted:?}, grass {grass:?}");
    assert!(
        painted[0] > 1.5 * painted[1],
        "the painted circle is red: {painted:?}"
    );
    assert!(grass[1] > 1.3 * grass[0], "the rest is green: {grass:?}");
    assert!(painted[0] > 1.8 * grass[0], "{painted:?} against {grass:?}");
    // Without layers the same ground is shaded by slope again (all grass on the flat).
    world.terrain.as_mut().unwrap().layers.clear();
    world.terrain.as_mut().unwrap().edits.clear();
    let hf = world.terrain.as_ref().unwrap().build().unwrap();
    assert!(r.sync(&world, Some(&hf)).is_empty());
    let p = r.render(&request(480, 320, camera)).unwrap();
    let plain = rgb_at(&p, &camera, [0.0, 0.0, 0.0], 4);
    assert!(plain[1] > plain[0], "{plain:?}");
}

/// A slope rising 1 in 12 to the north, with a cross slope and rolling bumps, 256 m at 2 m
/// cells; a main street climbing it, crossed by an avenue, a diagonal and a dirt lane.
fn street_world() -> (World, HeightField) {
    let cols = 17u32;
    let heights: Vec<f64> = (0..cols * cols)
        .map(|i| {
            let (c, r) = (f64::from(i % cols), f64::from(i / cols));
            let (x, z) = (c * 16.0 - 128.0, r * 16.0 - 128.0);
            -z / 12.0 + x * 0.02 + 1.5 * (x / 23.0).sin() * (z / 31.0).cos()
        })
        .collect();
    let terrain = Terrain::new(
        256.0,
        2.0,
        TerrainSource::Grid {
            cols,
            rows: cols,
            heights: heights.into(),
        },
    );
    let hf = terrain.build().unwrap();
    let mut world = World::new("streets", 3);
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 15.0;
    let roads = [
        (
            vec![[0.0, 110.0], [0.0, 30.0], [6.0, -30.0], [10.0, -110.0]],
            8.0,
            None,
            0,
        ),
        (vec![[-110.0, 0.0], [110.0, 4.0]], 7.0, None, 1),
        (vec![[-90.0, -90.0], [90.0, 70.0]], 6.0, None, 2),
        (
            vec![
                [-60.0, 60.0],
                [-20.0, 45.0],
                [10.0, 20.0],
                [40.0, 25.0],
                [80.0, 50.0],
            ],
            4.0,
            Some([0.20, 0.15, 0.10]),
            3,
        ),
    ];
    for (points, width_m, color, tier) in roads {
        let mut road = Road::new(points);
        road.width_m = width_m;
        road.tier = tier;
        if let Some(c) = color {
            road.color = c;
        }
        add(&mut world, [0.0, 0.0, 0.0], 0.0, Component::Road(road));
    }
    (world, hf)
}

#[test]
fn a_street_view_on_a_sloped_road_shows_only_asphalt_ahead() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (world, hf) = street_world();
    let built = gamecraft_render::roads::road_meshes(&world, Some(&hf));
    assert!(built.problems.is_empty(), "{:?}", built.problems);
    let eye_at = |x: f64, z: f64| [x, hf.height_at(x, z).unwrap() + 1.7, z];
    let camera = Camera {
        position: eye_at(0.0, 70.0),
        target: eye_at(1.0, 20.0),
        fov_y_deg: 60.0,
    };
    let mut bare = world.clone();
    let roads: Vec<_> = bare.entities().map(|e| e.id).collect();
    for id in roads {
        bare.remove_entity(id);
    }
    assert!(r.sync(&bare, Some(&hf)).is_empty());
    let without = r.render(&request(960, 540, camera)).unwrap();
    assert!(r.sync(&world, Some(&hf)).is_empty());
    let p = r.render(&request(960, 540, camera)).unwrap();
    save("render-roads.png", &p);
    println!(
        "roads: {} chunks, {} triangles, {} clips; frame {:?}, without roads {:?}",
        built.chunks.len(),
        built.triangles,
        built.clips,
        p.stats,
        without.stats
    );
    // Work: one item per chunk and colour, drawn at least once each, with all its triangles.
    assert!(p.stats.draws >= without.stats.draws + built.chunks.len() as u64);
    assert!(p.stats.triangles >= without.stats.triangles + built.triangles);
    // The road ahead (the lower middle of the picture) is asphalt: grey, and no grass shows
    // through it anywhere (z-fighting with the ground would).
    let (w, h) = (p.width as usize, p.height as usize);
    let (mut grass, mut n) = (0usize, 0usize);
    let mut sum = [0.0; 3];
    for y in h * 3 / 4..h {
        for x in w * 2 / 5..w * 3 / 5 {
            let i = (y * w + x) * 4;
            let [r, g, b] = [p.rgba[i], p.rgba[i + 1], p.rgba[i + 2]].map(f64::from);
            if g > r * 1.15 && g > b * 1.15 {
                grass += 1;
            }
            sum[0] += r;
            sum[1] += g;
            sum[2] += b;
            n += 1;
        }
    }
    let mean = sum.map(|s| s / n as f64);
    println!("road ahead: mean {mean:?}, {grass} of {n} pixels green");
    assert_eq!(grass, 0, "the ground shows through the road");
    let spread = mean.iter().copied().fold(f64::NEG_INFINITY, f64::max)
        - mean.iter().copied().fold(f64::INFINITY, f64::min);
    assert!(spread < 0.2 * mean[1] + 6.0, "asphalt is grey: {mean:?}");
    // Without the roads the same pixels are the green ground.
    let ground = mean_rgb(&without, (h * 3 / 4) as u32..h as u32);
    assert!(ground[1] > ground[0], "{ground:?}");
}

/// A PNG of `side` by `side`: a dark brown stripe on the last quarter of the rows (one edge
/// of the road once the image covers it: the near one, seen from the south), orange elsewhere.
fn striped_png(side: u32) -> Vec<u8> {
    let img = image::RgbaImage::from_fn(side, side, |_, y| {
        if y >= side * 3 / 4 {
            image::Rgba([40, 30, 20, 255])
        } else {
            image::Rgba([230, 120, 30, 255])
        }
    });
    let mut bytes = std::io::Cursor::new(Vec::new());
    img.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

/// The share of the rows the road fills in a picture (seen from above, from the south: rows
/// 45 to 67 % here) whose pixels `test` accepts, and their mean colour.
fn middle(p: &Picture, test: impl Fn([u64; 3]) -> bool) -> (f64, [f64; 3]) {
    let (w, h) = (p.width as usize, p.height as usize);
    let (mut hits, mut n) = (0usize, 0usize);
    let mut sum = [0.0; 3];
    for y in h * 9 / 20..h * 27 / 40 {
        for x in w / 8..w * 7 / 8 {
            let i = (y * w + x) * 4;
            let rgb = [p.rgba[i], p.rgba[i + 1], p.rgba[i + 2]].map(f64::from);
            if test(rgb.map(|v| v as u64)) {
                hits += 1;
            }
            for k in 0..3 {
                sum[k] += rgb[k];
            }
            n += 1;
        }
    }
    (hits as f64 / n as f64, sum.map(|v| v / n as f64))
}

#[test]
fn a_road_s_material_changes_its_picture_and_without_one_it_is_the_picture_it_was() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = flat(80.0);
    let mut road = Road::new(vec![[-30.0, 0.0], [30.0, 0.0]]);
    road.width_m = 8.0;
    road.ends = RoadEnds::Flat;
    let id = world
        .add_entity(EntityDraft {
            components: vec![Component::Road(road)],
            ..EntityDraft::default()
        })
        .unwrap();
    let camera = Camera {
        position: [0.0, 12.0, 16.0],
        target: [0.0, 0.0, -2.0],
        fov_y_deg: 60.0,
    };
    let shot = || request(480, 270, camera);
    let set = |world: &mut World, material: Option<RoadMaterial>, wear: Option<RoadWear>| {
        let road = world.entity_mut(id).unwrap().road_mut().unwrap();
        road.material = material;
        road.wear = wear;
    };
    // The flat road: asphalt, no problems. One frame to warm up, then the picture.
    assert!(r.sync(&world, Some(&hf)).is_empty());
    let _ = r.render(&shot()).unwrap();
    let flat = r.render(&shot()).unwrap();
    assert!(flat.problems.is_empty(), "{:?}", flat.problems);
    let orange =
        |rgb: [u64; 3]| rgb[0] > 110 && rgb[0] > rgb[1] * 13 / 10 && rgb[1] > rgb[2] * 12 / 10;
    let dark = |rgb: [u64; 3]| {
        rgb[0] > 30 && rgb[0] < 120 && rgb[0] > rgb[1] * 11 / 10 && rgb[1] > rgb[2] * 11 / 10
    };
    let (flat_orange, flat_mean) = middle(&flat, orange);
    let (flat_dark, _) = middle(&flat, dark);
    assert!(
        flat_orange < 0.001 && flat_dark < 0.001 && flat_mean[0] < flat_mean[1] + 6.0,
        "asphalt: {flat_orange} {flat_dark} {flat_mean:?}"
    );
    // A material whose file was not handed over: drawn flat, exactly, and said.
    set(
        &mut world,
        Some(RoadMaterial {
            base: Some("roads/stripes.png".into()),
            ..RoadMaterial::default()
        }),
        None,
    );
    let problems = r.sync(&world, Some(&hf));
    assert!(
        problems
            .iter()
            .any(|p| p.contains("stripes.png") && p.contains("flat colour")),
        "{problems:?}"
    );
    let _ = r.render(&shot()).unwrap();
    let missing = r.render(&shot()).unwrap();
    assert_eq!(missing.rgba, flat.rgba);
    // The file handed over: the next sync draws the image, in tiles across the road.
    r.provide_asset("roads/stripes.png", striped_png(16));
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    let _ = r.render(&shot()).unwrap();
    let striped = r.render(&shot()).unwrap();
    assert!(striped.problems.is_empty(), "{:?}", striped.problems);
    save("render-road-material.png", &striped);
    let (share, mean) = middle(&striped, orange);
    let (dark_share, _) = middle(&striped, dark);
    println!("striped: orange {share}, dark {dark_share}, mean {mean:?}");
    assert!(
        share > flat_orange + 0.15 && dark_share > flat_dark + 0.03,
        "the image is on the road: orange {share}, dark {dark_share} against {flat_orange} and \
         {flat_dark}; mean {mean:?}"
    );
    assert!(
        mean[0] - mean[2] > flat_mean[0] - flat_mean[2] + 40.0,
        "{mean:?} against {flat_mean:?}"
    );
    assert_ne!(striped.rgba, flat.rgba);
    // The stripe repeats with the tile: 8 m across on an 8 m road, the dark quarter is one
    // band along an edge. With a tile of 2 m across, four dark bands cross the road: a line
    // down the middle of the picture meets more of them.
    set(
        &mut world,
        Some(RoadMaterial {
            base: Some("roads/stripes.png".into()),
            repeat_m: Some([4.0, 2.0]),
            ..RoadMaterial::default()
        }),
        None,
    );
    assert!(r.sync(&world, Some(&hf)).is_empty());
    let _ = r.render(&shot()).unwrap();
    let tiled = r.render(&shot()).unwrap();
    let bands = |p: &Picture| {
        let (w, h) = (p.width as usize, p.height as usize);
        let (mut bands, mut last) = (0usize, None);
        for y in 0..h {
            let i = (y * w + w / 2) * 4;
            let rgb = [p.rgba[i], p.rgba[i + 1], p.rgba[i + 2]].map(f64::from);
            let class = if dark(rgb.map(|v| v as u64)) {
                Some(true)
            } else if orange(rgb.map(|v| v as u64)) {
                Some(false)
            } else {
                None
            };
            if let Some(c) = class {
                if last.is_some_and(|l| l != c) {
                    bands += 1;
                }
                last = Some(c);
            }
        }
        bands
    };
    let (striped_bands, tiled_bands) = (bands(&striped), bands(&tiled));
    println!("bands down the middle: {striped_bands} striped, {tiled_bands} tiled");
    assert!(striped_bands <= 3, "{striped_bands}");
    assert!(tiled_bands >= 6, "{tiled_bands}");
    assert_ne!(tiled.rgba, striped.rgba);
    // Wear: the tracks darken and the edges do not. Where the road runs down the middle
    // column, v is 0 at its far edge and 1 at its near one: a window a quarter of the way
    // down (a track) darkens, one near the far edge (no wear) stays.
    set(
        &mut world,
        Some(RoadMaterial {
            base: Some("roads/stripes.png".into()),
            ..RoadMaterial::default()
        }),
        Some(RoadWear {
            strength: 0.8,
            scale_m: 2.0,
        }),
    );
    assert!(r.sync(&world, Some(&hf)).is_empty());
    let _ = r.render(&shot()).unwrap();
    let worn = r.render(&shot()).unwrap();
    assert_ne!(worn.rgba, striped.rgba);
    save("render-road-material-worn.png", &worn);
    let (w, h) = (striped.width as usize, striped.height as usize);
    let class = |p: &Picture, y: usize| {
        let i = (y * w + w / 2) * 4;
        [p.rgba[i], p.rgba[i + 1], p.rgba[i + 2]].map(f64::from)
    };
    let on_road = |p: &Picture, y: usize| {
        let rgb = class(p, y).map(|v| v as u64);
        orange(rgb) || dark(rgb)
    };
    let far = (0..h).find(|&y| on_road(&striped, y)).unwrap();
    let near = (0..h).rev().find(|&y| on_road(&striped, y)).unwrap();
    // The mean red of a row over the middle third of the road's length, in both pictures:
    // where they differ most is a track; the first rows past the far edge (v near 0) do not
    // move. (v is not linear in the row: the road is seen at an angle.)
    let row_red = |p: &Picture, y: usize| -> f64 {
        (w / 3..2 * w / 3)
            .map(|x| f64::from(p.rgba[(y * w + x) * 4]))
            .sum::<f64>()
            / (w / 3) as f64
    };
    let mut best = (far, 0.0f64);
    let mut edge = 0.0f64;
    for y in far..=near {
        let drop = row_red(&worn, y) - row_red(&striped, y);
        if drop < best.1 {
            best = (y, drop);
        }
        if y - far < 5 {
            edge = edge.max(drop.abs());
        }
    }
    println!(
        "worn: rows {far} to {near}; the largest drop {} at row {} (red {} -> {}); the far \
         edge moves at most {edge}",
        best.1,
        best.0,
        row_red(&striped, best.0),
        row_red(&worn, best.0)
    );
    // The sunlit road is tone-mapped, so a track keeps more of its light than its albedo
    // does: a drop of 8 (of 255) is clear in the picture; the edges do not move.
    assert!(edge < 2.0, "the edge is worn: {edge}");
    assert!(best.1 < -8.0, "the track is not dark enough: {}", best.1);
    let sixth = (near - far) / 6;
    assert!(
        best.0 > far + sixth && best.0 < near - sixth,
        "the darkest track is at an edge: {} in {far}..{near}",
        best.0
    );
    // Without the material and the wear, the road is the flat picture it was, to the pixel.
    set(&mut world, None, None);
    assert!(r.sync(&world, Some(&hf)).is_empty());
    let _ = r.render(&shot()).unwrap();
    let again = r.render(&shot()).unwrap();
    assert_eq!(again.rgba, flat.rgba);
}
