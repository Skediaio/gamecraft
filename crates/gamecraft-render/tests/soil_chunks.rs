//! A dig redraws the chunks it touched (`docs/design/soil.md`, *In a running world*): on a
//! 400 x 400 m site at 2 m cells, Spoilbank's size, one take of radius 2 m uploads one terrain
//! chunk and its triangles, where a whole build of the scene uploads sixteen and the apron; a
//! dig at the corner of four chunks, under a road, draws as a whole rebuild of the same
//! document does, pixel for pixel within a tolerance; an undo of the dig draws the ground
//! before again, the same way; and with cells streamed, a dig replaces the chunks the resident
//! cells keep. The counts are what the renderer uploaded (AGENTS.md rule 18), never the
//! clock. The GPU tests skip without an adapter (and fail with
//! `GAMECRAFT_REQUIRE_GPU=1`). They write their pictures under `out/soil-chunks/` for a
//! person to look at.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_project::streaming::DEFAULT_BUDGET_BYTES;
use gamecraft_render::{
    Camera, Picture, PictureRequest, StreamingSettings, WorldRenderer, encode_png, headless_gpu,
};
use gamecraft_world::{Amount, Component, EntityDraft, Footprint, Ground, Road, Terrain, World};
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());

/// The adapter, held for the test's whole life: the tests of this file draw one at a time.
struct Adapter {
    device: wgpu::Device,
    queue: wgpu::Queue,
    _guard: MutexGuard<'static, ()>,
}

impl Adapter {
    /// A renderer of stills on the adapter.
    fn renderer(&self) -> WorldRenderer {
        WorldRenderer::new_for_stills(self.device.clone(), self.queue.clone())
    }
}

fn adapter() -> Option<Adapter> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some(Adapter {
            device: device.clone(),
            queue: queue.clone(),
            _guard: guard,
        }),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

/// The side of the site, metres: 201 samples at the default cell of 2 m, cut by the renderer
/// into chunks of 64 cells, so four chunks along a side and the chunk borders at -72 m and
/// 56 m (`mesh::TERRAIN_CHUNK_CELLS`).
const SITE_M: f64 = 400.0;

/// The samples of a side of the site.
const SAMPLES: usize = 201;

/// Where four chunks meet: the second chunk border along x and along z.
const CORNER: [f64; 2] = [56.0, 56.0];

const W: u32 = 640;
const H: u32 = 480;

/// Spoilbank's site: flat ground 400 m across at 2 m cells, at noon, with a road along x
/// through the corner of the four chunks.
fn site(road: bool) -> World {
    let mut world = World::new("site", 1);
    world.terrain = Some(Terrain::new(
        SITE_M,
        2.0,
        gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
    ));
    world.environment.time_of_day_h = 12.0;
    if road {
        world
            .add_entity(EntityDraft {
                name: "Haul road".into(),
                components: vec![Component::Road(Road::new(vec![
                    [-190.0, CORNER[1]],
                    [190.0, CORNER[1]],
                ]))],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world
}

/// A dig: `depth_m` over a disc of `radius_m` at `at`, as `soil.take` makes it, then the
/// ground rebuilt in the tiles it touched from the ground `before`. The world and its ground.
fn dig(
    mut world: World,
    before: &World,
    ground_before: &Ground,
    at: [f64; 2],
    radius_m: f64,
    depth_m: f64,
) -> (World, Ground) {
    let firm = ground_before
        .firm
        .clone()
        .unwrap_or_else(|| ground_before.field.clone());
    let taken = world
        .soil_take(
            &Footprint::Disc {
                center: at,
                radius_m,
                falloff: 0.0,
            },
            Amount::Depth(depth_m),
            Some(&firm),
        )
        .unwrap();
    assert!(taken.samples > 0, "the dig met the ground");
    let ground = world
        .rebuild_ground(before, ground_before)
        .unwrap()
        .unwrap();
    (world, ground)
}

fn picture(r: &mut WorldRenderer, at: [f64; 2]) -> Picture {
    r.render(&PictureRequest {
        width: W,
        height: H,
        camera: Camera {
            position: [at[0], 60.0, at[1] + 55.0],
            target: [at[0], 0.0, at[1]],
            fov_y_deg: 60.0,
        },
        time_s: 0.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
}

/// How many pixels of two pictures differ by more than `threshold` in a channel.
fn changed(a: &Picture, b: &Picture, threshold: u8) -> usize {
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(pa, pb)| (0..3).any(|k| pa[k].abs_diff(pb[k]) > threshold))
        .count()
}

/// Where two pictures differ by more than `threshold` in a channel: the box of the pixels
/// `[x0, y0, x1, y1]` (inclusive), how many there are, and by how much at most; `None` when
/// none do.
fn difference(a: &Picture, b: &Picture, threshold: u8) -> Option<([usize; 4], usize, u8)> {
    let mut box_: Option<[usize; 4]> = None;
    let (mut n, mut most) = (0, 0);
    for (i, (pa, pb)) in a
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .enumerate()
    {
        let by = (0..3).map(|k| pa[k].abs_diff(pb[k])).max().unwrap_or(0);
        if by <= threshold {
            continue;
        }
        let (x, y) = (i % a.width as usize, i / a.width as usize);
        n += 1;
        most = most.max(by);
        box_ = Some(match box_ {
            None => [x, y, x, y],
            Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
        });
    }
    box_.map(|box_| (box_, n, most))
}

fn save(name: &str, p: &Picture) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out/soil-chunks"),
        |out| std::path::PathBuf::from(out).join("soil-chunks"),
    );
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

#[test]
fn one_bite_on_a_400_m_site_uploads_the_one_chunk_it_touched() {
    let Some(gpu) = adapter() else {
        return;
    };
    let mut r = gpu.renderer();
    let world = site(false);
    let ground0 = world.build_ground().unwrap().unwrap();
    let problems = r.sync(&world, Some(&ground0.field));
    assert!(problems.is_empty(), "{problems:?}");
    let (chunks, triangles, builds) = (
        r.terrain_chunk_uploads(),
        r.scene_triangles_uploaded(),
        r.rebuild_count(),
    );
    // The whole scene: sixteen chunks and the apron, 200 x 200 cells of two triangles and
    // the apron's.
    assert_eq!(chunks, 17, "sixteen chunks and the apron");
    println!("a whole build of the site: {chunks} terrain chunks, {triangles} triangles");
    let cells = (SAMPLES - 1) * (SAMPLES - 1) * 2;
    assert!(
        triangles as usize >= cells,
        "{triangles} triangles for {cells} cells' triangles and the apron's"
    );

    // One bite of radius 2 m, a metre deep, at the centre: inside one chunk.
    let (after, ground1) = dig(world.clone(), &world, &ground0, [0.0, 0.0], 2.0, 1.0);
    let problems = r.sync(&after, Some(&ground1.field));
    assert!(problems.is_empty(), "{problems:?}");
    let (bite_chunks, bite_triangles) = (
        r.terrain_chunk_uploads() - chunks,
        r.scene_triangles_uploaded() - triangles,
    );
    println!("one bite of radius 2 m: {bite_chunks} terrain chunks, {bite_triangles} triangles");
    assert_eq!(r.ground_rebuild_count(), 1, "the dig was a partial rebuild");
    assert_eq!(
        r.rebuild_count(),
        builds,
        "the dig did not build the scene whole"
    );
    assert_eq!(bite_chunks, 1, "the chunk over the bite, and no other");
    let chunk_cells = 64 * 64 * 2;
    assert!(
        bite_triangles as usize <= chunk_cells,
        "{bite_triangles} triangles for one chunk of {chunk_cells}"
    );
    // The same world again: nothing.
    let problems = r.sync(&after, Some(&ground1.field));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.terrain_chunk_uploads() - chunks, bite_chunks);
    assert_eq!(r.ground_rebuild_count(), 1);
}

#[test]
fn a_dig_at_the_corner_of_four_chunks_under_a_road_draws_as_a_whole_rebuild_does() {
    let Some(gpu) = adapter() else {
        return;
    };
    let mut r = gpu.renderer();
    let world = site(true);
    let ground0 = world.build_ground().unwrap().unwrap();
    let problems = r.sync(&world, Some(&ground0.field));
    assert!(problems.is_empty(), "{problems:?}");
    let before = picture(&mut r, CORNER);
    save("road-corner-before.png", &before);
    let (chunks, triangles, builds) = (
        r.terrain_chunk_uploads(),
        r.scene_triangles_uploaded(),
        r.rebuild_count(),
    );

    // A pit ten metres round and three deep where four chunks meet: the four chunks, their
    // road meshes, and nothing else.
    let (after, ground1) = dig(world.clone(), &world, &ground0, CORNER, 10.0, 3.0);
    let problems = r.sync(&after, Some(&ground1.field));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.ground_rebuild_count(), 1, "the dig was a partial rebuild");
    assert_eq!(
        r.rebuild_count(),
        builds,
        "the dig did not build the scene whole"
    );
    let (pit_chunks, pit_triangles) = (
        r.terrain_chunk_uploads() - chunks,
        r.scene_triangles_uploaded() - triangles,
    );
    println!(
        "a pit at the corner of four chunks, under a road: {pit_chunks} chunks, {pit_triangles} triangles"
    );
    assert_eq!(pit_chunks, 4, "the four chunks over the pit");
    assert!(
        pit_triangles <= 4 * 64 * 64 * 2 + 4096,
        "{pit_triangles} triangles, the road's included"
    );
    let drawn = picture(&mut r, CORNER);
    save("road-corner-dug.png", &drawn);
    // The pit is seen: a good few thousand pixels changed, and they grew darker (a pit's
    // walls shade it) rather than lighter.
    assert!(
        changed(&before, &drawn, 16) > 3_000,
        "the pit is not in the picture"
    );

    // A whole rebuild of the same document, in a renderer of its own: the same picture.
    let mut whole = gpu.renderer();
    let problems = whole.sync(&after, Some(&ground1.field));
    assert!(problems.is_empty(), "{problems:?}");
    let reference = picture(&mut whole, CORNER);
    save("road-corner-whole.png", &reference);
    let seams = changed(&drawn, &reference, 2);
    if seams != 0 {
        println!(
            "the partial build against a fresh renderer's whole build: {:?}",
            difference(&drawn, &reference, 2)
        );
    }
    assert_eq!(seams, 0, "{seams} pixels differ from a whole rebuild");

    // The undo: the layer as it was, the ground before the dig, drawn as it was.
    let mut undone = after.clone();
    undone.soil = None;
    let ground2 = undone.rebuild_ground(&after, &ground1).unwrap().unwrap();
    assert_eq!(
        ground2.field.heights(),
        ground0.field.heights(),
        "the undo closes the pit exactly"
    );
    let problems = r.sync(&undone, Some(&ground2.field));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(
        r.ground_rebuild_count(),
        2,
        "the undo was a partial rebuild too"
    );
    assert_eq!(r.rebuild_count(), builds);
    let again = picture(&mut r, CORNER);
    save("road-corner-undone.png", &again);
    assert_eq!(changed(&before, &again, 2), 0, "the undo left a seam");
}

#[test]
fn a_dig_while_cells_are_streamed_replaces_the_chunks_the_resident_cells_keep() {
    let Some(gpu) = adapter() else {
        return;
    };
    // Cells of 64 m within 120 m of the corner of the four chunks are resident: the whole
    // terrain is not, so the scene is in parts.
    let settings = StreamingSettings {
        radius_m: 120.0,
        band_m: 0.0,
        cells_per_frame: 4,
        budget_bytes: DEFAULT_BUDGET_BYTES,
        cell_m: 64.0,
        memory_bytes: None,
        frustum_far_m: None,
    };
    let at = [CORNER[0], 60.0, CORNER[1] + 55.0];
    let world = site(true);
    let ground0 = world.build_ground().unwrap().unwrap();
    let mut r = gpu.renderer();
    r.set_streaming(settings).unwrap();
    r.set_view_point(at);
    let problems = r.sync(&world, Some(&ground0.field));
    assert!(problems.is_empty(), "{problems:?}");
    let before = picture(&mut r, CORNER);
    assert!(before.stats.streaming.on, "the cells are streamed");
    let (chunks, builds) = (r.terrain_chunk_uploads(), r.rebuild_count());

    let (after, ground1) = dig(world.clone(), &world, &ground0, CORNER, 10.0, 3.0);
    r.set_view_point(at);
    let problems = r.sync(&after, Some(&ground1.field));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.ground_rebuild_count(), 1, "the dig was a partial rebuild");
    assert_eq!(r.rebuild_count(), builds, "the parts were not built whole");
    let drawn = picture(&mut r, CORNER);
    save("road-corner-streamed-dug.png", &drawn);
    let replaced = r.terrain_chunk_uploads() - chunks;
    println!("a pit while cells are streamed: {replaced} terrain chunks replaced");
    assert!(
        (1..=4).contains(&replaced),
        "{replaced} chunks over the pit"
    );

    // A renderer of its own, streaming, building the parts whole for the same document.
    let mut whole = gpu.renderer();
    whole.set_streaming(settings).unwrap();
    whole.set_view_point(at);
    let problems = whole.sync(&after, Some(&ground1.field));
    assert!(problems.is_empty(), "{problems:?}");
    let reference = picture(&mut whole, CORNER);
    save("road-corner-streamed-whole.png", &reference);
    let seams = changed(&drawn, &reference, 2);
    if seams != 0 {
        println!(
            "the streamed partial build against a fresh renderer's: {:?}",
            difference(&drawn, &reference, 2)
        );
    }
    assert_eq!(
        seams, 0,
        "{seams} pixels differ from a whole build of the parts"
    );
}

/// One ground (`docs/decisions.md`, 2026-12-22, *One ground*), as Spoilbank plays it: a site
/// whose ground a road levels opens with a heap lying on it; a dig in another tile is rebuilt
/// in place from that ground, as a command on the running world rebuilds it; then a tool's
/// tick tips more on the heap, rebuilt in place from the ground after the dig, as the
/// simulation does. The renderer that followed every change, its chunks replaced where they
/// stand (B), draws what a fresh renderer draws from a whole build of the same document (A):
/// the pictures are the same to the pixel (within this file's tolerance of 2 in a channel,
/// which no pixel passes). Before 2026-12-22 the dig's rebuild kept the heap
/// under the ground before the soil outside its tiles, the tick laid it on again, and the
/// heap stood twice as high in B.
#[test]
fn a_heap_from_the_open_document_and_a_dig_elsewhere_draw_as_a_whole_build_does() {
    let Some(gpu) = adapter() else {
        return;
    };
    // The site with a road that levels its ground, along z = 120, away from the heap.
    let mut world = site(false);
    let mut road = Road::new(vec![[-190.0, 120.0], [190.0, 120.0]]);
    road.flatten = Some(gamecraft_world::RoadFlatten::new(4.0, None));
    world
        .add_entity(EntityDraft {
            name: "Haul road".into(),
            components: vec![Component::Road(road)],
            ..EntityDraft::default()
        })
        .unwrap();
    // The heap as the document has it when it is opened: in the first tile.
    const HEAP: [f64; 2] = [-100.0, -100.0];
    world.soil = Some(gamecraft_world::soil::SoilLayer::default());
    world
        .soil_put(
            &Footprint::Disc {
                center: HEAP,
                radius_m: 8.0,
                falloff: 0.0,
            },
            300.0,
            "earth",
        )
        .unwrap();
    let ground0 = world.build_ground().unwrap().unwrap();
    let mut r = gpu.renderer();
    let problems = r.sync(&world, Some(&ground0.field));
    assert!(problems.is_empty(), "{problems:?}");
    let builds = r.rebuild_count();

    // A dig in the last tile, rebuilt in the tiles it touched.
    let (dug, ground1) = dig(world.clone(), &world, &ground0, [120.0, 100.0], 4.0, 1.0);
    assert!(
        ground1.tiles.len() < ground1.tiles_total,
        "the dig rebuilt part of the ground: {:?}",
        ground1.tiles
    );
    let problems = r.sync(&dug, Some(&ground1.field));
    assert!(problems.is_empty(), "{problems:?}");

    // A tool's tick on the heap: more soil tipped there, the ground rebuilt in place.
    let mut tipped = dug.clone();
    tipped
        .soil_put(
            &Footprint::Disc {
                center: [HEAP[0] + 3.0, HEAP[1]],
                radius_m: 3.0,
                falloff: 0.0,
            },
            20.0,
            "earth",
        )
        .unwrap();
    let ground2 = tipped
        .reground_soil(dug.soil.as_ref(), &ground1)
        .unwrap()
        .unwrap();
    let problems = r.sync(&tipped, Some(&ground2.field));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(
        r.rebuild_count(),
        builds,
        "the dig and the tick replaced chunks; nothing built the scene whole"
    );
    let b = picture(&mut r, HEAP);
    save("one-ground-b-in-place.png", &b);

    // A: a whole build of the same document, in a renderer of its own.
    let ground_whole = tipped.build_ground().unwrap().unwrap();
    let mut whole = gpu.renderer();
    let problems = whole.sync(&tipped, Some(&ground_whole.field));
    assert!(problems.is_empty(), "{problems:?}");
    let a = picture(&mut whole, HEAP);
    save("one-ground-a-whole.png", &a);
    // The tolerance of this file's other comparisons of a replaced chunk with a whole build.
    let parted = changed(&a, &b, 2);
    if parted != 0 {
        println!(
            "the ground followed in place against a whole build: {:?}",
            difference(&a, &b, 2)
        );
    }
    assert_eq!(parted, 0, "{parted} pixels differ from a whole build");
}
