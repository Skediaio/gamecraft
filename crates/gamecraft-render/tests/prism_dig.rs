//! A dig beside a prism whose walls stand on the ground redraws the chunk it touched and that
//! prism's item, not the scene (`docs/design/soil.md`, *In a running world*). On the 400 m site
//! of `soil_chunks.rs` a crusher house stands with its walls down to the ground (`shape.base`
//! `terrain`). A bite 3 m from its corner cuts the three samples along its south wall: the one
//! chunk over them is replaced where it stands, and the mesh of the item that holds the house
//! is made again, its corner down in the dug ground; a prism on its base beside the pit and a
//! shed on the ground 150 m away keep their meshes, and the scene is not built whole. The
//! picture is a whole rebuild's of the same document, pixel for pixel, an undo draws the
//! ground before again, and with cells streamed the resident cell's item is made again the
//! same way. The counts are what the renderer uploaded (AGENTS.md rule 18), never the clock.
//! The GPU tests skip without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`). They write
//! their pictures under `out/prism-dig/` for a person to look at.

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
use gamecraft_world::{
    Amount, Component, EntityDraft, Footprint, Ground, Shape, ShapeKind, Terrain, World,
    prism::Base,
};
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

/// The side of the site, metres: 201 samples at the default cell of 2 m.
const SITE_M: f64 = 400.0;

/// Where the crusher house's south-west corner stands: between the samples (6, 10) and
/// (8, 10), so that the ground under it is the mean of the two and the wall's end follows
/// the one the bite cuts.
const CORNER: [f64; 2] = [7.0, 10.0];

/// The bite: its centre, 3 m west of the corner, its radius and its depth. With the falloff 0
/// it cuts the samples (2, 10), (4, 10) and (6, 10) two metres deep, and no other.
const BITE: [f64; 2] = [4.0, 10.0];
const BITE_RADIUS_M: f64 = 2.0;
const BITE_DEPTH_M: f64 = 2.0;

const W: u32 = 640;
const H: u32 = 480;

/// The triangles of one terrain chunk of the site: 64 by 64 cells of two.
const CHUNK_TRIANGLES: u64 = 64 * 64 * 2;

/// A prism standing at `position`, its outline around it, `height_m` high, on `base`.
fn prism(position: [f64; 3], outline: [[f64; 2]; 4], height_m: f64, base: Base) -> EntityDraft {
    EntityDraft {
        components: vec![Component::Shape(Shape {
            kind: ShapeKind::Prism,
            outline: outline.to_vec(),
            height_m: Some(height_m),
            base,
            color: [0.8, 0.78, 0.7],
            ..Shape::default()
        })],
        position,
        ..EntityDraft::default()
    }
}

/// Spoilbank's site, flat ground 400 m across at 2 m cells at noon, with what stands beside
/// where the machines dig, all one colour: the crusher house, its walls down to the ground
/// (`shape.base` `terrain`), from x = 7 to 31 and z = -10 to 10 and 5 m high; a weighbridge
/// office on its base, 8 m square and 3 m high, south of the house (x = 6 to 14, z = 22 to
/// 30); and a shed 150 m east, its walls down to the ground too, 12 m square and 4 m high.
/// The world, and the three entities in that order.
fn site() -> (World, [gamecraft_world::EntityId; 3]) {
    let mut world = World::new("site", 1);
    world.terrain = Some(Terrain::new(
        SITE_M,
        2.0,
        gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
    ));
    world.environment.time_of_day_h = 12.0;
    let mut add = |name: &str, mut draft: EntityDraft| {
        draft.name = name.into();
        world.add_entity(draft).unwrap()
    };
    let house = add(
        "Crusher house",
        prism(
            [19.0, 0.0, 0.0],
            [[-12.0, -10.0], [12.0, -10.0], [12.0, 10.0], [-12.0, 10.0]],
            5.0,
            Base::Terrain,
        ),
    );
    let office = add(
        "Weighbridge office",
        prism(
            [10.0, 0.0, 26.0],
            [[-4.0, -4.0], [4.0, -4.0], [4.0, 4.0], [-4.0, 4.0]],
            3.0,
            Base::Flat,
        ),
    );
    let shed = add(
        "Far shed",
        prism(
            [150.0, 0.0, 0.0],
            [[-6.0, -6.0], [6.0, -6.0], [6.0, 6.0], [-6.0, 6.0]],
            4.0,
            Base::Terrain,
        ),
    );
    (world, [house, office, shed])
}

/// How many triangles the walls and the roof of the prism of entity `id` hold over `ground`:
/// what its item uploads when they are made again.
fn prism_triangles(world: &World, id: gamecraft_world::EntityId, ground: &Ground) -> u64 {
    let e = world.entity(id).unwrap();
    let shape = e.visible_shape().unwrap();
    shape
        .surface(e, Some(&ground.field), false)
        .unwrap()
        .triangle_count() as u64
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

/// The camera: south-west of the corner, over the house's roof, looking down at the pit and
/// the corner.
fn camera() -> Camera {
    Camera {
        position: [CORNER[0] - 10.0, 12.0, CORNER[1] + 18.0],
        target: [CORNER[0] + 2.0, 1.5, CORNER[1] - 2.0],
        fov_y_deg: 60.0,
    }
}

fn picture(r: &mut WorldRenderer) -> Picture {
    r.render(&PictureRequest {
        width: W,
        height: H,
        camera: camera(),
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
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out/prism-dig"),
        |out| std::path::PathBuf::from(out).join("prism-dig"),
    );
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

#[test]
fn a_bite_beside_a_building_on_the_ground_redraws_its_wall_and_the_chunk_not_the_scene() {
    let Some(gpu) = adapter() else {
        return;
    };
    let mut r = gpu.renderer();
    let (world, [house, office, shed]) = site();
    let ground0 = world.build_ground().unwrap().unwrap();
    // The house's walls stand on the ground, the office's on its base.
    let (house_before, office_before, shed_before) = (
        prism_triangles(&world, house, &ground0),
        prism_triangles(&world, office, &ground0),
        prism_triangles(&world, shed, &ground0),
    );
    assert!(house_before > 0 && office_before > 0 && shed_before > 0);
    let problems = r.sync(&world, Some(&ground0.field));
    assert!(problems.is_empty(), "{problems:?}");
    let before = picture(&mut r);
    save("corner-before.png", &before);
    let (chunks, triangles, builds) = (
        r.terrain_chunk_uploads(),
        r.scene_triangles_uploaded(),
        r.rebuild_count(),
    );

    // One bite 3 m from the house's corner, two metres deep: the ground under the corner
    // drops a metre, so the wall's end goes down with it.
    let (after, ground1) = dig(
        world.clone(),
        &world,
        &ground0,
        BITE,
        BITE_RADIUS_M,
        BITE_DEPTH_M,
    );
    let under = ground1.field.height_at(CORNER[0], CORNER[1]).unwrap();
    assert!(
        (under + BITE_DEPTH_M / 2.0).abs() < 1.0e-6,
        "the ground under the corner is the mean of the cut sample and the one beside: {under}"
    );
    let house_after = prism_triangles(&after, house, &ground1);
    let problems = r.sync(&after, Some(&ground1.field));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.ground_rebuild_count(), 1, "the dig was a partial rebuild");
    assert_eq!(
        r.rebuild_count(),
        builds,
        "the dig did not build the scene whole"
    );
    let (bite_chunks, bite_triangles) = (
        r.terrain_chunk_uploads() - chunks,
        r.scene_triangles_uploaded() - triangles,
    );
    println!(
        "a bite beside a building on the ground: {bite_chunks} terrain chunks, {bite_triangles} \
         triangles (the chunk's {CHUNK_TRIANGLES} and the house's {house_after})"
    );
    assert_eq!(bite_chunks, 1, "the chunk over the bite, and no other");
    // The chunk, and the house's walls and roof made again over the dug ground; not the
    // office's, which stands on its base, nor the shed's, 150 m away.
    assert_eq!(
        bite_triangles,
        CHUNK_TRIANGLES + house_after,
        "the chunk and the house's item, nothing else"
    );
    assert_eq!(
        house_after, house_before,
        "a wall's triangles do not depend on the ground"
    );
    let _ = (office_before, shed_before);
    let drawn = picture(&mut r);
    save("corner-dug.png", &drawn);
    // The pit and the wall's end are seen.
    let moved = changed(&before, &drawn, 16);
    println!("{moved} pixels changed by more than 16 levels");
    assert!(moved > 500, "the pit is not in the picture");

    // A whole rebuild of the same document, in a renderer of its own: the same picture.
    let mut whole = gpu.renderer();
    let problems = whole.sync(&after, Some(&ground1.field));
    assert!(problems.is_empty(), "{problems:?}");
    let reference = picture(&mut whole);
    save("corner-whole.png", &reference);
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
    let undone_triangles = r.scene_triangles_uploaded() - triangles - bite_triangles;
    assert_eq!(
        undone_triangles,
        CHUNK_TRIANGLES + house_before,
        "the undo made the chunk and the house's item again"
    );
    let again = picture(&mut r);
    save("corner-undone.png", &again);
    assert_eq!(changed(&before, &again, 2), 0, "the undo left a seam");

    // The same document again: nothing.
    let problems = r.sync(&undone, Some(&ground2.field));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(
        r.scene_triangles_uploaded() - triangles,
        bite_triangles + undone_triangles
    );
}

#[test]
fn a_dig_beside_a_building_while_cells_are_streamed_draws_as_a_whole_rebuild_does() {
    let Some(gpu) = adapter() else {
        return;
    };
    // Cells of 64 m within 120 m of the camera are resident: the whole terrain is not, so
    // the scene is in parts; the house's cell and the pit's chunk are among them, the
    // shed's cell is not.
    let settings = StreamingSettings {
        radius_m: 120.0,
        band_m: 0.0,
        cells_per_frame: 4,
        budget_bytes: DEFAULT_BUDGET_BYTES,
        cell_m: 64.0,
        memory_bytes: None,
        frustum_far_m: None,
    };
    let at = camera().position;
    let (world, [house, ..]) = site();
    let ground0 = world.build_ground().unwrap().unwrap();
    let mut r = gpu.renderer();
    r.set_streaming(settings).unwrap();
    r.set_view_point(at);
    let problems = r.sync(&world, Some(&ground0.field));
    assert!(problems.is_empty(), "{problems:?}");
    let before = picture(&mut r);
    assert!(before.stats.streaming.on, "the cells are streamed");
    let (chunks, triangles, builds) = (
        r.terrain_chunk_uploads(),
        r.scene_triangles_uploaded(),
        r.rebuild_count(),
    );

    let (after, ground1) = dig(
        world.clone(),
        &world,
        &ground0,
        BITE,
        BITE_RADIUS_M,
        BITE_DEPTH_M,
    );
    let house_after = prism_triangles(&after, house, &ground1);
    r.set_view_point(at);
    let problems = r.sync(&after, Some(&ground1.field));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.ground_rebuild_count(), 1, "the dig was a partial rebuild");
    assert_eq!(r.rebuild_count(), builds, "the parts were not built whole");
    let replaced = r.terrain_chunk_uploads() - chunks;
    let uploaded = r.scene_triangles_uploaded() - triangles;
    println!(
        "a bite beside a building while cells are streamed: {replaced} terrain chunks replaced, \
         {uploaded} triangles (the chunk's {CHUNK_TRIANGLES} and the house's {house_after})"
    );
    assert_eq!(
        replaced, 1,
        "the chunk over the pit, which the resident cells keep"
    );
    assert_eq!(
        uploaded,
        CHUNK_TRIANGLES + house_after,
        "the chunk and the house's item"
    );
    let drawn = picture(&mut r);
    save("corner-streamed-dug.png", &drawn);
    let moved = changed(&before, &drawn, 16);
    println!("{moved} pixels changed by more than 16 levels");
    assert!(moved > 500, "the pit is not in the picture");

    // A renderer of its own, streaming, building the parts whole for the same document.
    let mut whole = gpu.renderer();
    whole.set_streaming(settings).unwrap();
    whole.set_view_point(at);
    let problems = whole.sync(&after, Some(&ground1.field));
    assert!(problems.is_empty(), "{problems:?}");
    let reference = picture(&mut whole);
    save("corner-streamed-whole.png", &reference);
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
