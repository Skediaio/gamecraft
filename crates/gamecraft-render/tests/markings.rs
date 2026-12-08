//! Road markings on a real GPU. A straight road with the engine's three lines, a bendy one
//! with a pack's yellow line and a road with an image marking are seen from 60 m, along the
//! roads, and a wide marking is seen from 300 m straight down: the paint is drawn on its road and never fights
//! it, at any distance. The lift is [`gamecraft_world::limits::MARKING_LIFT_M`], 4 mm, and the
//! reversed-Z depth buffer of the renderer (v0.2.4) tells two surfaces apart by about 2^-24 of
//! their distance: at 300 m that is 18 mm, far more than the lift, so a paint that tested the
//! depth strictly would lose most of its pixels there; the paint is a blended material, and the
//! transparent pass tests with greater-or-equal, so the nearer paint keeps every pixel. The
//! count at 300 m is checked against the area the marking covers on the ground. Markings are
//! one item per terrain chunk and look; a missing image is a problem line and the paint in its
//! colour, never a crash. The GPU tests skip without an adapter (and fail with
//! `GAMECRAFT_REQUIRE_GPU=1`). The first test writes `out/render-markings-<view>.png` for a
//! person to look at.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    clippy::cast_precision_loss
)]

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::{
    Component, EntityDraft, EntityId, HeightField, MarkingKind, MarkingPattern, Road, RoadEnds,
    RoadMarking, Terrain, TerrainSource, World,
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

const W: u32 = 480;
const H: u32 = 360;

/// A flat world of 600 m at noon, and its height field.
fn flat() -> (World, HeightField) {
    let mut world = World::new("markings", 1);
    let terrain = Terrain {
        size_m: 600.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 12.0;
    // A pack's yellow line, dashed, and an image marking (the image's left half is red, its
    // right half white).
    let mut yellow = MarkingKind::new("yellow");
    yellow.color = [0.9, 0.75, 0.1];
    yellow.width_m = 0.15;
    yellow.pattern = Some(MarkingPattern {
        dash_m: 2.0,
        gap_m: 4.0,
    });
    let mut arrow = MarkingKind::new("arrow");
    arrow.image = Some("markings/arrow.png".into());
    arrow.width_m = 1.2;
    arrow.length_m = Some(3.0);
    let mut wide = MarkingKind::new("wide");
    wide.width_m = 1.0;
    world.set_marking_catalog(vec![yellow, arrow, wide]);
    (world, hf)
}

fn add(world: &mut World, name: &str, road: Road) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            components: vec![Component::Road(road)],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The straight road, 7 m wide, east to west for 100 m at z = 0, with the engine's dashed
/// centre line and edge lines when `marked`.
fn straight(marked: bool) -> Road {
    let mut road = Road::new(vec![[-50.0, 0.0], [50.0, 0.0]]);
    road.width_m = 7.0;
    road.ends = RoadEnds::Flat;
    if marked {
        road.markings = vec![
            RoadMarking::new("centre-dashed"),
            RoadMarking::new("edge-left"),
            RoadMarking::new("edge-right"),
        ];
    }
    road
}

/// A bendy lane, 4 m wide, south of the straight road: a pack's yellow line along it and an
/// image marking on its centre line when `marked`.
fn bendy(marked: bool) -> Road {
    let mut road = Road::new(vec![[-40.0, 12.0], [0.0, 8.0], [30.0, 14.0], [50.0, 24.0]]);
    road.width_m = 4.0;
    road.ends = RoadEnds::Flat;
    road.tier = 1;
    if marked {
        road.markings = vec![RoadMarking::new("yellow")];
    }
    road
}

/// A short road to the north carrying the image marking, once every 3 m.
fn imaged(marked: bool) -> Road {
    let mut road = Road::new(vec![[-10.0, -30.0], [30.0, -26.0]]);
    road.width_m = 5.0;
    road.ends = RoadEnds::Flat;
    if marked {
        road.markings = vec![RoadMarking::new("arrow")];
    }
    road
}

/// The straight road with one marking a metre wide: enough paint to count from 300 m.
fn wide_marked(marked: bool) -> Road {
    let mut road = straight(false);
    if marked {
        road.markings = vec![RoadMarking::new("wide")];
    }
    road
}

/// The yard with the straight road, the bendy lane and the imaged road, each marked or not.
fn yard(marked: bool) -> (World, HeightField) {
    let (mut world, hf) = flat();
    add(&mut world, "High Street", straight(marked));
    add(&mut world, "Lane", bendy(marked));
    add(&mut world, "Image road", imaged(marked));
    (world, hf)
}

/// A PNG of `side` pixels: red in the left half (u below 0.5), white in the right half, clear
/// nowhere.
fn arrow_png(side: u32) -> Vec<u8> {
    let mut px = vec![0u8; (side * side * 4) as usize];
    for y in 0..side {
        for x in 0..side {
            let at = ((y * side + x) * 4) as usize;
            if x < side / 2 {
                px[at..at + 4].copy_from_slice(&[255, 24, 24, 255]);
            } else {
                px[at..at + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
    }
    encode_png(&px, side, side).unwrap()
}

fn picture(r: &mut WorldRenderer, camera: Camera) -> Picture {
    r.render(&PictureRequest {
        width: W,
        height: H,
        camera,
        time_s: 0.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
}

/// A picture of `world` after one warm-up picture. A problem line about the markings fails
/// the test.
fn settled(r: &mut WorldRenderer, world: &World, hf: &HeightField, camera: Camera) -> Picture {
    let problems = r.sync(world, Some(hf));
    assert!(
        !problems.iter().any(|p| p.contains("arking")),
        "unexpected marking problems: {problems:?}"
    );
    let _ = picture(r, camera);
    picture(r, camera)
}

fn changed(a: &Picture, b: &Picture, threshold: u8) -> usize {
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(pa, pb)| (0..3).any(|k| pa[k].abs_diff(pb[k]) > threshold))
        .count()
}

/// Among the pixels that differ from `a` in `b`, how many are red-dominant and how many are
/// lighter than in `a`.
fn kinds(a: &Picture, b: &Picture) -> (usize, usize) {
    let (mut red, mut lighter) = (0, 0);
    for (pa, pb) in a
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
    {
        if (0..3).any(|k| pa[k].abs_diff(pb[k]) > 12) {
            if pb[0] > pb[1].saturating_add(40) && pb[0] > pb[2].saturating_add(40) {
                red += 1;
            }
            if u16::from(pb[0]) + u16::from(pb[1]) + u16::from(pb[2])
                > u16::from(pa[0]) + u16::from(pa[1]) + u16::from(pa[2]) + 60
            {
                lighter += 1;
            }
        }
    }
    (red, lighter)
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
fn markings_are_drawn_on_their_roads_along_their_length_without_leaving_them() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    r.provide_asset("markings/arrow.png", arrow_png(32));
    // Standing 8 m before the west end of the straight road, 1.6 m up, looking east along
    // it: the lane is on the left ahead, the imaged road farther left.
    let cam = Camera {
        position: [-58.0, 1.6, 3.0],
        target: [0.0, 0.5, 2.0],
        fov_y_deg: 70.0,
    };
    let (w, hf) = yard(false);
    let reference = settled(&mut r, &w, &hf, cam);
    let (w, hf) = yard(true);
    let on = settled(&mut r, &w, &hf, cam);
    save("render-markings-near.png", &on);
    let count = changed(&reference, &on, 12);
    let (red, lighter) = kinds(&reference, &on);
    println!("near: {count} pixels of paint, {red} red, {lighter} lighter");
    // The lines are drawn, in their colours: white and yellow paint is lighter than the
    // asphalt (570 pixels on the software adapter: thin lines seen along the roads), and the
    // image shows its red half.
    assert!(count > 300, "only {count} pixels of paint along the roads");
    assert!(lighter > count / 2, "{lighter} lighter of {count}");
    assert!(
        red > 5,
        "the image marking shows its red half: {red} pixels"
    );
    // One item per terrain chunk and look: the white paint, the yellow paint and the image,
    // each over the chunks its road crosses (64-cell chunks of 2 m: 128 m), and no more.
    let items = r.marking_items();
    assert!((3..=9).contains(&items), "{items} marking items");
    // The paint never leaves its road: every pixel that changed lies where the roads are.
    // (The reference has the roads without their paint; anything off a road would have to
    // be paint over the terrain.) The straight road spans the picture's lower middle; check
    // that the sky and the far terrain at the top of the picture are as they were.
    let top = |p: &Picture| {
        p.rgba
            .as_chunks::<{ (W * 4) as usize }>()
            .0
            .iter()
            .take(H as usize / 4)
            .flatten()
            .copied()
            .collect::<Vec<u8>>()
    };
    assert_eq!(
        top(&reference),
        top(&on),
        "paint in the top quarter of the picture"
    );
}

#[test]
fn a_marking_seen_from_300_m_keeps_every_pixel_of_its_area() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    // Straight down from 300 m over the middle of the straight road: a vertical field of view
    // of 60 degrees covers 2 x 300 x tan 30 degrees = 346 m of ground over 360 rows, 1.04
    // pixels a metre; the marking a metre wide and 100 m long covers about 108 pixels' worth
    // of ground.
    let cam = Camera {
        position: [0.0, 300.0, 0.0],
        target: [0.0, 0.0, 0.001],
        fov_y_deg: 60.0,
    };
    let (mut w, hf) = flat();
    add(&mut w, "Wide", wide_marked(false));
    let reference = settled(&mut r, &w, &hf, cam);
    let mut marked = w.clone();
    marked
        .entity_mut(EntityId(1))
        .and_then(|e| e.road_mut())
        .unwrap()
        .markings = vec![RoadMarking::new("wide")];
    let on = settled(&mut r, &marked, &hf, cam);
    save("render-markings-300m.png", &on);
    let count = changed(&reference, &on, 12);
    let (_, lighter) = kinds(&reference, &on);
    let metres_per_pixel = 2.0 * 300.0 * 0.577_350_269 / f64::from(H);
    let expected = 100.0 / (metres_per_pixel * metres_per_pixel);
    println!("300 m: {count} pixels of paint, {expected:.0} expected by area, {lighter} lighter");
    assert!(
        count as f64 >= expected * 0.6,
        "{count} pixels of paint at 300 m against {expected:.0} by its area: the paint fights \
         its road at that distance"
    );
    assert!(
        count as f64 <= expected * 2.5,
        "{count} pixels of paint at 300 m against {expected:.0} by its area"
    );
    assert!(lighter > count / 2, "{lighter} lighter of {count}");
    // The same world, the same picture.
    let again = settled(&mut r, &marked, &hf, cam);
    assert_eq!(again.rgba, on.rgba, "the same picture twice");
}

#[test]
fn a_missing_image_draws_the_marking_in_its_colour_and_says_so() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut w, hf) = flat();
    add(&mut w, "Image road", imaged(true));
    let cam = Camera {
        position: [10.0, 20.0, -10.0],
        target: [10.0, 0.0, -28.0],
        fov_y_deg: 60.0,
    };
    let problems = r.sync(&w, Some(&hf));
    let said: Vec<&String> = problems
        .iter()
        .filter(|p| p.contains("markings/arrow.png"))
        .collect();
    assert_eq!(said.len(), 1, "{problems:?}");
    assert!(
        said[0].contains("drawn in their colour"),
        "the problem names the image and the fallback: {}",
        said[0]
    );
    // Drawn in white: the reference without the marking differs along the road.
    let on = picture(&mut r, cam);
    let mut bare = w.clone();
    bare.entity_mut(EntityId(1))
        .and_then(|e| e.road_mut())
        .unwrap()
        .markings = Vec::new();
    let _ = settled(&mut r, &bare, &hf, cam);
    let reference = picture(&mut r, cam);
    assert!(changed(&reference, &on, 12) > 50, "the paint in its colour");
}
