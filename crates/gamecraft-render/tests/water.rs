//! Water on a real GPU: two ponds at different levels both draw as water (blue where the
//! grass was), each in the picture's statistics with its tier; a river draws as water along
//! its course and bend, and only there, and one that narrows as wide as it is at each place;
//! a river with a bed is drawn in the valley it cut into a meadow above it, where without the
//! bed it lies buried; the pictures are written to `out/render-water*.png`. The GPU tests skip without an adapter
//! (and fail with `GAMECRAFT_REQUIRE_GPU=1`). The plan (the sea, the ponds, what is not drawn) and the
//! triangulation are tested without a GPU in `src/water.rs` and `src/mesh.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::{
    Component, EntityDraft, River, RiverBed, RiverCourse, Terrain, TerrainSource, Water, World,
};
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());

fn renderer() -> Option<(MutexGuard<'static, ()>, WorldRenderer)> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some((guard, WorldRenderer::new(device.clone(), queue.clone()))),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

fn flat() -> (World, gamecraft_world::HeightField) {
    let mut world = World::new("meadow", 1);
    let terrain = Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 14.0;
    (world, hf)
}

fn pond(name: &str, at: [f64; 3], half: f64) -> EntityDraft {
    EntityDraft {
        name: name.into(),
        position: at,
        components: vec![Component::Water(Water::new(
            0.0,
            vec![[-half, -half], [half, -half], [half, half], [-half, half]],
        ))],
        ..EntityDraft::default()
    }
}

fn picture(r: &mut WorldRenderer, camera: Camera) -> Picture {
    r.render(&PictureRequest {
        width: 320,
        height: 240,
        camera,
        time_s: 0.0,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

/// The pixel (x, y) of a world point in a picture of `aspect`, if it is in front.
fn pixel(camera: &Camera, point: [f64; 3], p: &Picture) -> Option<(usize, usize)> {
    let [nx, ny] = camera.project(point, f64::from(p.width) / f64::from(p.height))?;
    let x = ((nx + 1.0) * 0.5 * f64::from(p.width)) as usize;
    let y = ((1.0 - ny) * 0.5 * f64::from(p.height)) as usize;
    Some((x.min(p.width as usize - 1), y.min(p.height as usize - 1)))
}

/// Mean (r, g, b) of a square of `half` pixels around (x, y).
fn around(p: &Picture, at: (usize, usize), half: usize) -> [f64; 3] {
    let (w, h) = (p.width as usize, p.height as usize);
    let mut sum = [0.0; 3];
    let mut n = 0.0;
    for y in at.1.saturating_sub(half)..(at.1 + half).min(h) {
        for x in at.0.saturating_sub(half)..(at.0 + half).min(w) {
            let i = (y * w + x) * 4;
            for (k, s) in sum.iter_mut().enumerate() {
                *s += f64::from(p.rgba[i + k]);
            }
            n += 1.0;
        }
    }
    sum.map(|s| s / n)
}

/// That `at` is water over the meadow of `dry`, and by how much: how much darker in red and in
/// green and how much bluer the picture is there than the dry one, each the mean over a square
/// of `half` pixels around the pixel. VisionCraft draws a pond as one transparent surface
/// blended over the opaque scene: the bed shows through, darker (the water transmits
/// `exp(-0.94 path)` of the light), with the water's dark blue and a little of the sky over it.
/// Over grass that is teal, red the lowest, and the deeper the darker: the stills of the brook
/// read 34, 26, 14 at 0.5 m and 13, 10, 9 at 0.1 m. The thresholds sit under the faintest water
/// of these stills and over the meadow's own variation (1.6). Blue over red by 15, the pond
/// test's rule, holds for 0.6 m of water in one place: it fails at every point of a brook this
/// shallow. The rule is against ground that is grass: over a bed lighter than grass (the rock
/// of a river bed's bank) shallow water is bluer than the meadow but brighter, and only its
/// comparison with its own bed, dry, shows the water.
fn is_water(
    p: &Picture,
    dry: &Picture,
    camera: &Camera,
    at: [f64; 3],
    half: usize,
    label: &str,
) -> [f64; 3] {
    let Some(pixel) = pixel(camera, at, p) else {
        panic!("{label} is out of view");
    };
    let wet_c = around(p, pixel, half);
    let dry_c = around(dry, pixel, half);
    let change = [
        dry_c[0] - wet_c[0],
        dry_c[1] - wet_c[1],
        wet_c[2] - dry_c[2],
    ];
    println!(
        "{label} dry {dry_c:?} wet {wet_c:?}: darker by {} {}, bluer by {}",
        change[0], change[1], change[2]
    );
    assert!(
        change[0] >= 6.0 && change[1] >= 5.0 && change[2] >= 3.0,
        "{label} is water: {wet_c:?} over the meadow {dry_c:?}, darker by {} {} and bluer by {}",
        change[0],
        change[1],
        change[2]
    );
    change
}

/// How far from the course the pixel (x, y) of `p` meets the brook's surface: the ray through
/// the pixel's centre is cast at the surface's height, which the nearest point of the course
/// gives, twice over.
fn meets(camera: &Camera, course: &RiverCourse, p: &Picture, x: usize, y: usize) -> f64 {
    let aspect = f64::from(p.width) / f64::from(p.height);
    let ndc = [
        (x as f64 + 0.5) / f64::from(p.width) * 2.0 - 1.0,
        1.0 - (y as f64 + 0.5) / f64::from(p.height) * 2.0,
    ];
    let dir = camera
        .direction(ndc, aspect)
        .expect("the camera looks somewhere");
    let eye = glam::DVec3::from_array(camera.position);
    let mut level = 0.0;
    let mut across = f64::MAX;
    for _ in 0..3 {
        let hit = eye + dir * ((level - eye.y) / dir.y);
        if let Some(at) = course.nearest(hit.x, hit.z) {
            level = at.level;
            across = at.across_m;
        }
    }
    across
}

/// Saves a still to `out/` at the workspace root, or to `GAMECRAFT_OUT_DIR` when set.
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
fn two_ponds_at_different_levels_both_draw_and_say_how_they_were_reflected() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = flat();
    // Medium: one planar pass and screen-space reflections, so the ponds' tiers differ.
    r.set_quality(gamecraft_render::Quality::Medium);
    let camera = Camera {
        position: [0.0, 14.0, 18.0],
        target: [0.0, 0.0, 0.0],
        fov_y_deg: 50.0,
    };
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    let dry = picture(&mut r, camera);
    assert!(dry.stats.water.is_empty() && dry.stats.water_areas == 0);
    // A pond 0.6 m deep over the middle, and a tarn 1 m up to its right: both draw.
    let big = world
        .add_entity(pond("Pond", [0.0, 0.6, 0.0], 6.0))
        .unwrap();
    let tarn = world
        .add_entity(pond("Tarn", [10.0, 1.0, -2.0], 2.0))
        .unwrap();
    let problems = r.sync(&world, Some(&hf));
    assert!(
        !problems.iter().any(|p| p.contains("not drawn")),
        "every area is drawn: {problems:?}"
    );
    let wet = picture(&mut r, camera);
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("render-water-dry.png"),
        encode_png(&dry.rgba, dry.width, dry.height).unwrap(),
    )
    .unwrap();
    std::fs::write(
        dir.join("render-water.png"),
        encode_png(&wet.rgba, wet.width, wet.height).unwrap(),
    )
    .unwrap();
    // Both are in the picture's statistics, by entity, with their levels and a tier; a
    // picture is drawn at the highest quality, where both get a planar pass.
    assert_eq!(wet.stats.water_areas, 2);
    let rows: Vec<(u64, f64, String)> = wet
        .stats
        .water
        .iter()
        .map(|w| (w.entity.0, w.level_m, w.tier.clone()))
        .collect();
    assert_eq!(rows.len(), 2, "{rows:?}");
    for (entity, level) in [(big.0, 0.6), (tarn.0, 1.0)] {
        let row = rows
            .iter()
            .find(|r| r.0 == entity)
            .unwrap_or_else(|| panic!("{entity} not in {rows:?}"));
        assert!((row.1 - level).abs() < 1e-3, "{row:?}");
        assert_eq!(row.2, "planar", "{row:?}");
    }
    // Grass is green; the pond over it is water (VisionCraft's pond material: dark, the sky
    // and the bed through it): bluer and darker than the grass.
    let mid = (wet.width as usize / 2, wet.height as usize / 2);
    let dry_c = around(&dry, mid, 8);
    let wet_c = around(&wet, mid, 8);
    println!("dry {dry_c:?} wet {wet_c:?}");
    assert!(dry_c[1] > dry_c[2], "grass: {dry_c:?}");
    assert!(
        wet_c[2] > wet_c[0] + 15.0 && wet_c[0] < dry_c[0] - 30.0 && wet_c[1] < dry_c[1] - 20.0,
        "water: {wet_c:?} over grass {dry_c:?}"
    );
    // The tarn: water where the meadow was.
    let at = pixel(&camera, [10.0, 1.0, -2.0], &wet).expect("the tarn is in view");
    let tarn_dry = around(&dry, at, 3);
    let tarn_wet = around(&wet, at, 3);
    println!("tarn dry {tarn_dry:?} wet {tarn_wet:?}");
    assert!(
        tarn_wet[2] > tarn_wet[0] + 15.0 && tarn_wet[0] < tarn_dry[0] - 30.0,
        "the tarn is water: {tarn_wet:?} over grass {tarn_dry:?}"
    );
    // Without water again, the surfaces go and the picture is the meadow's.
    let ids: Vec<_> = world.entities().map(|e| e.id).collect();
    world.remove_entities(&ids);
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    let again = picture(&mut r, camera);
    let again_c = around(&again, mid, 8);
    for (a, b) in again_c.iter().zip(dry_c) {
        assert!((a - b).abs() < 0.5, "{again_c:?} vs {dry_c:?}");
    }
    assert!(again.stats.water.is_empty());
}

#[test]
fn a_river_draws_as_water_along_its_course_and_only_there() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = flat();
    let camera = Camera {
        position: [0.0, 20.0, 24.0],
        target: [0.0, 0.0, 0.0],
        fov_y_deg: 50.0,
    };
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    let dry = picture(&mut r, camera);
    assert!(dry.stats.water.is_empty() && dry.stats.water_areas == 0);
    // A brook 6 m wide from (-10, 4) through (0, 0) to (6, -8): its surface falls from 0.5 m
    // to 0.3 m to 0.1 m over the flat meadow, running at 1 m/s.
    let brook = world
        .add_entity(EntityDraft {
            name: "Brook".into(),
            position: [-10.0, 0.5, 4.0],
            components: vec![Component::Water(Water::with_river(
                River::new(
                    vec![[0.0, 0.0], [10.0, -4.0], [16.0, -12.0]],
                    vec![0.0, -0.2, -0.4],
                )
                .with_speed(1.0),
            ))],
            ..EntityDraft::default()
        })
        .unwrap();
    let problems = r.sync(&world, Some(&hf));
    assert!(
        !problems.iter().any(|p| p.contains("not drawn")),
        "the river is drawn: {problems:?}"
    );
    let wet = picture(&mut r, camera);
    save("render-water-river-dry.png", &dry);
    save("render-water-river.png", &wet);
    // One water surface in the picture's statistics: the brook, by entity, with the level its
    // reflection plane was at (the top of what is visible of it: its source) and a planar pass.
    assert_eq!(wet.stats.water_areas, 1, "{:?}", wet.stats.water);
    let row = &wet.stats.water[0];
    assert_eq!(row.entity, brook, "{row:?}");
    assert!((row.level_m - 0.5).abs() < 0.05, "{row:?}");
    assert_eq!(row.tier, "planar", "{row:?}");
    // Water is where the simulation says so: the same surface `gamecraft_world` gives every
    // reader, at the source, over the bend (the outside of it too) and at the mouth.
    let areas = gamecraft_world::water_areas(&world);
    let course = areas[0].river.as_ref().unwrap();
    assert!(course.covers(-10.0, 4.0) && course.covers(0.0, 0.0) && course.covers(6.0, -8.0));
    let source = is_water(&wet, &dry, &camera, [-10.0, 0.5, 4.0], 3, "the source");
    let bend = is_water(&wet, &dry, &camera, [0.0, 0.3, 0.0], 3, "the bend");
    // The outside of the bend: 2 m from the corner, on the side the course turns away from,
    // where the strip closes the corner.
    let place = course.place(1.21, 1.59).expect("in the water");
    assert!(place.across_m < 3.0);
    is_water(
        &wet,
        &dry,
        &camera,
        [1.21, place.level, 1.59],
        3,
        "the outside of the bend",
    );
    let mouth = is_water(&wet, &dry, &camera, [6.0, 0.1, -8.0], 3, "the mouth");
    // In proportion to the depth: the brook is 0.5 m deep at its source, 0.3 m at the bend and
    // 0.1 m at its mouth over the flat meadow, and the deeper the darker.
    for (k, channel) in ["red", "green"].into_iter().enumerate() {
        assert!(
            source[k] > bend[k] + 2.0 && bend[k] > mouth[k] + 2.0,
            "darker in {channel} along the course: {source:?}, {bend:?}, {mouth:?}"
        );
    }
    // Drawn once. VisionCraft blends a water surface over the scene, so water that two
    // triangles of the strip cover reads darker: the darkest water of the brook is its deepest,
    // at its source, and no pixel well inside the course is darker in red than the source's
    // water by 5. (Inside the bend the two quads overlapped, and a dark kite lay on the inner
    // bank: 69 pixels of the still at 69 to 72 against 78.)
    let source_at = pixel(&camera, [-10.0, 0.5, 4.0], &wet).expect("the source is in view");
    let source_red = around(&dry, source_at, 3)[0] - source[0];
    let (mut darkest, mut darker) = (f64::MAX, 0_usize);
    for y in 0..wet.height as usize {
        for x in 0..wet.width as usize {
            if meets(&camera, course, &wet, x, y) < 2.5 {
                let red = f64::from(wet.rgba[(y * wet.width as usize + x) * 4]);
                darkest = darkest.min(red);
                darker += usize::from(red < source_red - 5.0);
            }
        }
    }
    println!(
        "the brook's darkest water {darkest}; {darker} pixels darker than the source's {source_red} by 5"
    );
    assert_eq!(
        darker, 0,
        "{darker} pixels of the brook darker than the source's water ({source_red}) by 5; the darkest {darkest}"
    );
    // And nowhere else: a metre beyond the bank is still the meadow, pixel for pixel.
    for (x, z) in [(2.43, 3.18), (-10.0, 8.0), (-3.0, -3.0)] {
        assert!(!course.covers(x, z), "({x}, {z}) is not water");
        let pixel = pixel(&camera, [x, 0.0, z], &wet).expect("in view");
        let wet_c = around(&wet, pixel, 2);
        let dry_c = around(&dry, pixel, 2);
        println!("bank ({x}, {z}) dry {dry_c:?} wet {wet_c:?}");
        assert!(
            wet_c[1] > wet_c[2] && (wet_c[0] - dry_c[0]).abs() < 12.0,
            "({x}, {z}) is still grass: {wet_c:?} vs {dry_c:?}"
        );
    }
    // Moving the brook's entity carries its water: its old bed is the meadow again, and its
    // new course is water.
    world.entity_mut(brook).unwrap().position = [4.0, 0.5, -12.0];
    let problems = r.sync(&world, Some(&hf));
    assert!(
        !problems.iter().any(|p| p.contains("not drawn")),
        "the river is drawn: {problems:?}"
    );
    let moved = picture(&mut r, camera);
    save("render-water-river-moved.png", &moved);
    assert_eq!(moved.stats.water_areas, 1, "{:?}", moved.stats.water);
    is_water(
        &moved,
        &dry,
        &camera,
        [4.0, 0.5, -12.0],
        3,
        "the source, moved",
    );
    for (x, z) in [(-10.0, 4.0), (0.0, 0.0), (1.21, 1.59)] {
        let pixel = pixel(&camera, [x, 0.0, z], &moved).expect("in view");
        let moved_c = around(&moved, pixel, 3);
        let dry_c = around(&dry, pixel, 3);
        assert!(
            (moved_c[0] - dry_c[0]).abs() < 12.0,
            "({x}, {z}) is meadow again: {moved_c:?} vs {dry_c:?}"
        );
    }
}

/// Mean (r, g, b) of a square of `half` pixels around the pixel of the world point `at`.
fn colour(camera: &Camera, at: [f64; 3], p: &Picture, half: usize) -> [f64; 3] {
    around(p, pixel(camera, at, p).expect("in view"), half)
}

#[test]
fn a_river_with_a_bed_is_drawn_in_the_valley_it_cut() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    // A meadow 2 m above the river's surface, 64 m at cells of a metre, seen from the south.
    let mut world = World::new("valley", 1);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 2.0 },
        ..Default::default()
    });
    world.environment.time_of_day_h = 14.0;
    let camera = Camera {
        position: [0.0, 18.0, 26.0],
        target: [0.0, 0.0, 0.0],
        fov_y_deg: 50.0,
    };
    let bare = world.terrain.clone().unwrap().build().unwrap();
    assert_eq!(r.sync(&world, Some(&bare)), Vec::<String>::new());
    let dry = picture(&mut r, camera);
    // A river along the x axis from one side of the meadow to the other, its surface at 0, 10 m
    // wide. Without a bed it lies 2 m under the meadow: drawn, but buried.
    let id = world
        .add_entity(EntityDraft {
            name: "River".into(),
            position: [-32.0, 0.0, 0.0],
            components: vec![Component::Water(Water::with_river(
                River::new(vec![[0.0, 0.0], [64.0, 0.0]], vec![0.0; 2]).with_width(10.0),
            ))],
            ..EntityDraft::default()
        })
        .unwrap();
    let whole = world.build_ground().unwrap().unwrap();
    assert!(whole.natural.is_none(), "nothing is cut yet");
    let problems = r.sync(&world, Some(&whole.field));
    assert!(
        !problems.iter().any(|p| p.contains("not drawn")),
        "the river is drawn: {problems:?}"
    );
    let buried = picture(&mut r, camera);
    save("render-water-river-buried.png", &buried);
    assert_eq!(buried.stats.water_areas, 1, "{:?}", buried.stats.water);
    for (x, z) in [(0.0, 0.0), (0.0, 4.0), (0.0, -4.0), (-10.0, 0.0)] {
        let dry_c = colour(&camera, [x, 2.0, z], &dry, 3);
        let buried_c = colour(&camera, [x, 2.0, z], &buried, 3);
        println!("buried ({x}, {z}): dry {dry_c:?}, with the river under it {buried_c:?}");
        assert!(
            (0..3).all(|k| (dry_c[k] - buried_c[k]).abs() < 4.0),
            "({x}, {z}): the meadow hides the river: {buried_c:?} against {dry_c:?}"
        );
    }
    // With a bed 1.5 m deep, banks of one for one and a blend of 2 m, cut into the meadow: the
    // floor 1.5 m down out to 3.5 m from the centre line, the bank rising to the surface at
    // 5 m (the water's edge), and the blend up the meadow's 2 m from 5 to 7 m.
    world
        .entity_mut(id)
        .unwrap()
        .water_mut()
        .unwrap()
        .river
        .as_mut()
        .unwrap()
        .bed = Some(RiverBed::new(1.5).with_bank_slope(1.0).with_blend_m(2.0));
    let whole = world.build_ground().unwrap().unwrap();
    assert!(whole.natural.is_some(), "the meadow's own field is kept");
    r.set_natural_heights(whole.natural.as_ref());
    let problems = r.sync(&world, Some(&whole.field));
    assert!(
        !problems.iter().any(|p| p.contains("not drawn")),
        "the river is drawn: {problems:?}"
    );
    let cut = picture(&mut r, camera);
    save("render-water-river-bed.png", &cut);
    assert_eq!(cut.stats.water_areas, 1, "{:?}", cut.stats.water);
    // What this view makes of the valley. The camera looks down at 35 degrees (40 at the near
    // crest, 31 at 4 m past the middle), so a sample shows not the point it is taken at but
    // what the view meets behind it. Through the surface from 4.6 m out on this side to 1.2 m
    // past the middle the view goes on down to the floor, under all of the water's 1.5 m: dark
    // blue, water over the meadow's ground by `is_water`'s rule.
    let mid = is_water(&cut, &dry, &camera, [0.0, 0.0, 0.0], 3, "mid-stream");
    for x in [-14.0, 14.0] {
        is_water(
            &cut,
            &dry,
            &camera,
            [x, 0.0, 0.0],
            3,
            "mid-stream along the course",
        );
    }
    for x in [-10.0, 10.0] {
        is_water(
            &cut,
            &dry,
            &camera,
            [x, 0.0, 4.0],
            2,
            "near the bank, this side",
        );
    }
    // The far bank above the water is seen head-on, all along the river. The cut's ground is
    // steep there, 45 degrees (the bank one for one, and the blend's 2 m over 2 m), and the
    // picture paints steep ground as rock (`mesh::layer_weights`: grass is gone at 35 degrees,
    // all rock from 45): light and of little hue, lighter than the meadow it was cut out of,
    // in red and in blue.
    let places = [-10.0, 0.0, 10.0];
    let mut rock = [[0.0; 3]; 3];
    for (x, slot) in places.iter().zip(rock.iter_mut()) {
        let meadow = colour(&camera, [*x, 2.0, -6.0], &dry, 2);
        *slot = colour(&camera, [*x, 1.0, -6.0], &cut, 2);
        println!("the far bank ({x}, 1, -6): {slot:?} where the meadow was {meadow:?}");
        assert!(
            slot[0] > meadow[0] + 20.0 && slot[2] > meadow[2] + 20.0,
            "({x}, 1, -6) is the light rock of the far bank: {slot:?} against the meadow \
             {meadow:?}"
        );
    }
    // Near the far edge, a metre inside it, the view meets the bank's slope under 0.4 m of
    // water: the rock shows through, with a little of the sky's reflection over it. Light rock
    // under so little water is bluer than the meadow, and brighter, not darker: `is_water`'s
    // rule against the meadow cannot hold there. Against its own bed the water shows: it
    // passes less of the rock's light than the dry rock sends up, so over the water the bank
    // is darker than the dry rock above the edge.
    for (x, rock) in places.into_iter().zip(rock) {
        let meadow = colour(&camera, [x, 0.0, -4.0], &dry, 2);
        let shallow = colour(&camera, [x, 0.0, -4.0], &cut, 2);
        println!(
            "near the far edge ({x}, 0, -4): {shallow:?} over the bank's rock {rock:?}, where \
             the meadow was {meadow:?}"
        );
        assert!(
            shallow[2] > meadow[2] + 3.0 && shallow[0] > meadow[0],
            "({x}, 0, -4) is shallow water over light rock, bluer than the meadow: {shallow:?} \
             against {meadow:?}"
        );
        assert!(
            rock[0] > shallow[0] + 6.0 && rock[1] > shallow[1] + 5.0,
            "({x}, 0, -4) is water over the bank's rock: {shallow:?} against the dry rock \
             {rock:?}"
        );
    }
    // In proportion to the depth, down the far bank: the view meets the slope under 0.2 m of
    // water half a metre inside the edge (4.5 m out), under 0.6 m at 3.5 m out, under 1.0 m at
    // 2.5 m out, and the floor in mid-stream under all 1.5 m. The deeper the darker.
    let mut shallower = colour(&camera, [0.0, 0.0, -4.5], &cut, 2);
    println!("the far bank under 0.2 m of water: {shallower:?}");
    for (z, depth_m) in [(-3.5, 0.6), (-2.5, 1.0), (0.0, 1.5)] {
        let deeper = colour(&camera, [0.0, 0.0, z], &cut, 2);
        println!("under {depth_m} m of water: {deeper:?}");
        assert!(
            deeper[0] < shallower[0] - 6.0 && deeper[1] < shallower[1] - 6.0,
            "{depth_m} m of water over the bank is darker than the shallower water before it: \
             {deeper:?} against {shallower:?}"
        );
        shallower = deeper;
    }
    // Beyond the valley the meadow is what it was, pixel for pixel: behind the near crest,
    // which hides the near bank (the view of it is flatter than the slope), a metre past it,
    // and 2 m past the end of the blend on either side.
    for (x, z) in [
        (0.0, 8.0),
        (-10.0, 8.0),
        (0.0, -9.0),
        (0.0, 9.0),
        (-12.0, 12.0),
    ] {
        let dry_c = colour(&camera, [x, 2.0, z], &dry, 2);
        let cut_c = colour(&camera, [x, 2.0, z], &cut, 2);
        println!("meadow ({x}, {z}): dry {dry_c:?}, with the valley {cut_c:?}");
        assert!(
            (0..3).all(|k| (dry_c[k] - cut_c[k]).abs() < 6.0),
            "({x}, {z}) is the meadow again: {cut_c:?} against {dry_c:?}"
        );
    }
    assert!(mid[0] >= 6.0, "{mid:?}");
}

#[test]
fn a_river_that_narrows_is_drawn_as_wide_as_it_is_at_each_place() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = flat();
    let camera = Camera {
        position: [0.0, 26.0, 20.0],
        target: [0.0, 0.0, 0.0],
        fov_y_deg: 50.0,
    };
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    let dry = picture(&mut r, camera);
    // A river along the x axis from (-16, 0) through (0, 0) to (16, 0), 0.5 m over the flat
    // meadow: 10 m wide at its source and its mouth and 3 m wide at its middle point.
    world
        .add_entity(EntityDraft {
            name: "Narrows".into(),
            position: [-16.0, 0.5, 0.0],
            components: vec![Component::Water(Water::with_river(
                River::new(vec![[0.0, 0.0], [16.0, 0.0], [32.0, 0.0]], vec![0.0; 3])
                    .with_width(10.0)
                    .with_speed(1.0)
                    .with_widths(vec![None, Some(3.0), None]),
            ))],
            ..EntityDraft::default()
        })
        .unwrap();
    let problems = r.sync(&world, Some(&hf));
    assert!(
        !problems.iter().any(|p| p.contains("not drawn")),
        "the river is drawn: {problems:?}"
    );
    let wet = picture(&mut r, camera);
    save("render-water-river-narrows.png", &wet);
    assert_eq!(wet.stats.water_areas, 1, "{:?}", wet.stats.water);
    let areas = gamecraft_world::water_areas(&world);
    let course = areas[0].river.as_ref().unwrap();
    // Water where the course says water: mid-stream all along, and 4 m from the centre line
    // near the source and near the mouth, where the river is over 9 m wide.
    for (x, z, label) in [
        (-14.0, 0.0, "mid-stream near the source"),
        (0.0, 0.0, "mid-stream at the narrow point"),
        (14.0, 0.0, "mid-stream near the mouth"),
        (-14.0, 3.5, "towards the bank near the source"),
        (14.0, -3.5, "towards the bank near the mouth"),
    ] {
        assert!(course.covers(x, z), "({x}, {z}) is water");
        is_water(&wet, &dry, &camera, [x, 0.5, z], 2, label);
    }
    // And meadow where it says none: 3.5 m from the centre line at the narrow point, where a
    // river of one width (10 m) would be water, on either side.
    for (x, z) in [(0.0, 3.5), (0.0, -3.5), (2.0, 3.5), (-2.0, -3.5)] {
        assert!(!course.covers(x, z), "({x}, {z}) is not water");
        let pixel = pixel(&camera, [x, 0.0, z], &wet).expect("in view");
        let wet_c = around(&wet, pixel, 2);
        let dry_c = around(&dry, pixel, 2);
        println!("beside the narrows ({x}, {z}) dry {dry_c:?} wet {wet_c:?}");
        assert!(
            wet_c[1] > wet_c[2] && (wet_c[0] - dry_c[0]).abs() < 12.0,
            "({x}, {z}) is still grass: {wet_c:?} vs {dry_c:?}"
        );
    }
    // The strip is as wide as the river is there: across it, every quarter of a metre, the
    // places that are darker than the meadow by what water is.
    let wet_width_at = |x: f64| {
        let mut n = 0;
        let mut z = -6.0;
        while z <= 6.0 {
            if let Some(at) = pixel(&camera, [x, 0.5, z], &wet) {
                let (w, d) = (around(&wet, at, 1), around(&dry, at, 1));
                n += usize::from(d[0] - w[0] >= 6.0 && d[1] - w[1] >= 5.0);
            }
            z += 0.25;
        }
        n as f64 * 0.25
    };
    let (at_source, at_narrows) = (wet_width_at(-14.0), wet_width_at(0.0));
    println!("drawn {at_source} m wide near the source, {at_narrows} m at the narrow point");
    assert!(
        (at_source - 9.125).abs() < 1.5 && (at_narrows - 3.0).abs() < 1.0,
        "drawn {at_source} m wide near the source (9.125 m) and {at_narrows} m at the narrow \
         point (3 m)"
    );
}

#[test]
fn a_river_through_a_valley_is_drawn_in_it() {
    // The still of the design: the same brook in a meadow that lies just under its surface
    // and rises into low hills from 5 m off its course, 64 m across at 2 m cells.
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let course = RiverCourse::new(
        vec![[-10.0, 0.5, 4.0], [0.0, 0.3, 0.0], [6.0, 0.1, -8.0]],
        6.0,
        1.0,
    );
    let nodes = 33u32;
    let heights: Vec<f64> = (0..nodes * nodes)
        .map(|i| {
            let (x, z) = (
                -32.0 + 2.0 * f64::from(i % nodes),
                -32.0 + 2.0 * f64::from(i / nodes),
            );
            // The brook's surface along its course, near enough by x; the meadow lies 0.45 m
            // under it, and the hills (1 to 4 m) stand back from the water.
            let surface = (0.5 - 0.02 * (x + 10.0)).clamp(0.1, 0.5);
            let off = course.nearest(x, z).map_or(40.0, |place| place.across_m);
            let rise = ((off - 5.0) / 12.0).clamp(0.0, 1.0);
            surface - 0.45 + rise * rise * (2.5 + 1.5 * (x * 0.21).cos() * (z * 0.17).cos())
        })
        .collect();
    let terrain = Terrain::new(
        64.0,
        2.0,
        TerrainSource::Grid {
            cols: nodes,
            rows: nodes,
            heights: heights.into(),
        },
    );
    let hf = terrain.build().unwrap();
    let mut world = World::new("valley", 1);
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 14.0;
    let camera = Camera {
        position: [-2.0, 22.0, 26.0],
        target: [-2.0, 0.0, -2.0],
        fov_y_deg: 50.0,
    };
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    let dry = picture(&mut r, camera);
    assert!(dry.stats.water.is_empty());
    world
        .add_entity(EntityDraft {
            name: "Brook".into(),
            position: [-10.0, 0.5, 4.0],
            components: vec![Component::Water(Water::with_river(
                River::new(
                    vec![[0.0, 0.0], [10.0, -4.0], [16.0, -12.0]],
                    vec![0.0, -0.2, -0.4],
                )
                .with_speed(1.0),
            ))],
            ..EntityDraft::default()
        })
        .unwrap();
    let problems = r.sync(&world, Some(&hf));
    assert!(
        !problems.iter().any(|p| p.contains("not drawn")),
        "the river is drawn: {problems:?}"
    );
    let wet = picture(&mut r, camera);
    save("render-water-river-valley-dry.png", &dry);
    save("render-water-river-valley.png", &wet);
    assert_eq!(wet.stats.water_areas, 1, "{:?}", wet.stats.water);
    // Water where the brook runs, over the meadow it lies in: at its source, the bend and its
    // mouth, each read from the course the picture was planned from.
    let planned = gamecraft_world::water_areas(&world);
    let course = planned[0].river.as_ref().unwrap();
    for (label, at) in [
        ("the source", [-10.0, 0.5, 4.0]),
        ("the bend", [0.0, 0.3, 0.0]),
        ("the mouth", [6.0, 0.1, -8.0]),
    ] {
        assert!(course.covers(at[0], at[2]), "{label}");
        is_water(&wet, &dry, &camera, at, 2, label);
    }
}
