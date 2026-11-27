//! Water on a real GPU: two ponds at different levels both draw as water (blue where the
//! grass was), each in the picture's statistics with its tier; the pictures are written to
//! `out/render-water*.png`. The GPU tests skip without an adapter (and fail with
//! `GAMECRAFT_REQUIRE_GPU=1`). The plan (the sea, the ponds, what is not drawn) and the
//! triangulation are tested without a GPU in `src/water.rs` and `src/mesh.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::{Component, EntityDraft, Terrain, TerrainSource, Water, World};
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
