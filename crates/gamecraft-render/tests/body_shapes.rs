//! A body the simulation moves is drawn by instances that follow it between builds: the scene
//! is not built whole when it moves, and what hangs on it (a child) follows too. Before, any
//! change of where a body or a child of one stood built the scene whole: Spoilbank's vehicles
//! are boxes on bodies and joints, the simulation moves them at every tick, and every frame of
//! the window built the scene again (`docs/decisions.md`, 2026-12-22).
//!
//! A body's shape takes no part in a cell's far level, as a character's does not: its own item
//! draws at every distance. A static entity's child stays a cell's. What a moved body draws is
//! what a whole build of the same document draws, in the whole world's scene and with cells
//! streamed.
//!
//! The GPU tests skip without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_project::streaming::{DEFAULT_BUDGET_BYTES, StreamingSettings};
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, headless_gpu};
use gamecraft_world::{
    Body, Component, EntityDraft, EntityId, Shape, ShapeKind, Terrain, TerrainLayer, TerrainSource,
    World,
};
use std::sync::{Mutex, MutexGuard, OnceLock};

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

/// A world of bare earth, 2 km square, at noon.
fn earth() -> World {
    let mut world = World::new("body shapes", 1);
    world.terrain = Some(Terrain {
        size_m: 2048.0,
        cell_m: 32.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        layers: vec![TerrainLayer {
            name: "earth".into(),
            color: [0.34, 0.26, 0.16],
            roughness: 0.9,
            material: None,
            made_of: None,
        }]
        .into(),
        ..Terrain::default()
    });
    world.environment.time_of_day_h = 12.0;
    world
}

fn box_of(size: [f64; 3], color: [f32; 3]) -> Component {
    Component::Shape(Shape {
        visible: true,
        kind: ShapeKind::Box,
        size,
        color,
        solid: true,
        ..Shape::default()
    })
}

/// The lid of the crate: a shape without a collider, as a child of a body must be (its
/// collider would shove the body it hangs on).
fn lid_of(size: [f64; 3], color: [f32; 3]) -> Component {
    Component::Shape(Shape {
        visible: true,
        kind: ShapeKind::Box,
        size,
        color,
        solid: false,
        ..Shape::default()
    })
}

struct Site {
    /// The crate on a body, and its lid (a child of the crate).
    crate_: EntityId,
    /// The chimney, a child of the wall that stands still.
    chimney: EntityId,
}

/// A wall with a chimney beside a crate on a body with a lid: the wall and the crate are the
/// same colour.
fn site(world: &mut World) -> Site {
    let wall = world
        .add_entity(EntityDraft {
            name: "Wall".into(),
            position: [-6.0, 1.5, 0.0],
            components: vec![box_of([3.0, 3.0, 0.4], [0.7, 0.7, 0.68])],
            ..EntityDraft::default()
        })
        .unwrap();
    let chimney = world
        .add_entity_under(
            EntityDraft {
                name: "Chimney".into(),
                position: [0.0, 2.1, 0.0],
                components: vec![box_of([0.6, 0.6, 0.6], [0.5, 0.2, 0.1])],
                ..EntityDraft::default()
            },
            wall,
        )
        .unwrap();
    let crate_ = world
        .add_entity(EntityDraft {
            name: "Crate".into(),
            position: [0.0, 0.5, 0.0],
            components: vec![
                box_of([1.0, 1.0, 1.0], [0.7, 0.7, 0.68]),
                Component::Body(Body::of_mass(40.0)),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let lid = world
        .add_entity_under(
            EntityDraft {
                name: "Lid".into(),
                position: [0.0, 0.55, 0.0],
                components: vec![lid_of([1.1, 0.1, 1.1], [0.4, 0.3, 0.2])],
                ..EntityDraft::default()
            },
            crate_,
        )
        .unwrap();
    assert_eq!(world.entity(lid).unwrap().parent, Some(crate_));
    Site { crate_, chimney }
}

/// The crate slides 4 m east and turns a quarter: its lid with it, as the simulation moves
/// what hangs on a body.
fn slide(world: &mut World, site: &Site) {
    world
        .place_entity(site.crate_, [4.0, 0.5, 0.0], 90.0)
        .unwrap();
}

fn view() -> Camera {
    Camera {
        position: [0.0, 7.0, 16.0],
        target: [0.0, 1.0, 0.0],
        fov_y_deg: 60.0,
    }
}

fn picture(r: &mut WorldRenderer) -> Picture {
    r.render(&PictureRequest {
        width: 320,
        height: 180,
        camera: view(),
        time_s: 36000.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
}

/// Pixels of two pictures of one size that differ in a channel.
fn differing(a: &Picture, b: &Picture) -> usize {
    assert_eq!((a.width, a.height), (b.width, b.height));
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(a, b)| a[..3] != b[..3])
        .count()
}

#[test]
fn a_body_that_moves_rebuilds_nothing_and_draws_as_a_whole_build_does() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut w = earth();
    let site = site(&mut w);
    let mut r = WorldRenderer::new_for_stills(device.clone(), queue.clone());
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    let still = picture(&mut r);
    let given = r.instance_lists() + r.instance_writes() + r.instance_list_moves();

    slide(&mut w, &site);
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(
        r.rebuild_count(),
        1,
        "a body that moves does not build the scene"
    );
    assert_eq!(r.ground_rebuild_count(), 0);
    // Since 2026-12-24 an instance that stays in its ground cell is written where it is, and
    // since 2026-12-25 a list one of whose instances left its cell is given as a move.
    assert!(
        r.instance_lists() + r.instance_writes() + r.instance_list_moves() > given,
        "the lists it is in were given again, or its instances written where they are"
    );

    // What it draws is a whole build's.
    let moved = picture(&mut r);
    assert!(
        differing(&still, &moved) > 200,
        "the crate and its lid are drawn where they stand now"
    );
    let mut fresh = WorldRenderer::new_for_stills(device, queue);
    assert_eq!(fresh.sync(&w, None), Vec::<String>::new());
    let whole = picture(&mut fresh);
    assert_eq!(
        differing(&moved, &whole),
        0,
        "the moved body draws as a whole build of the same document draws"
    );

    // The wall's child stands still: a child of what stands still is a cell's, and nothing
    // moved it.
    w.entity_mut(site.chimney).unwrap().position = [-6.0, 3.9, 0.0];
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(
        r.rebuild_count(),
        2,
        "a child of what stands still builds the scene as before"
    );

    // The same document again builds nothing.
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(r.rebuild_count(), 2);
}

#[test]
fn a_body_that_moves_while_cells_are_streamed_rebuilds_no_part_and_draws_as_a_whole_build_does() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    // Cells of 64 m within 120 m of the camera are resident: the whole terrain is not, so
    // the scene is in parts.
    let settings = StreamingSettings {
        radius_m: 120.0,
        band_m: 0.0,
        cells_per_frame: 4,
        budget_bytes: DEFAULT_BUDGET_BYTES,
        cell_m: 64.0,
        memory_bytes: None,
        frustum_far_m: None,
    };
    let at = view().position;
    let mut w = earth();
    let site = site(&mut w);
    let ground = w.build_ground().unwrap().unwrap();
    let mut r = WorldRenderer::new_for_stills(device.clone(), queue.clone());
    r.set_streaming(settings).unwrap();
    r.set_view_point(at);
    assert_eq!(r.sync(&w, Some(&ground.field)), Vec::<String>::new());
    let still = picture(&mut r);
    assert!(still.stats.streaming.on, "the cells are streamed");
    let builds = r.rebuild_count();
    let (items, uploaded) = (r.item_count(), r.scene_triangles_uploaded());

    slide(&mut w, &site);
    r.set_view_point(at);
    assert_eq!(r.sync(&w, Some(&ground.field)), Vec::<String>::new());
    assert_eq!(r.rebuild_count(), builds, "the parts were not built whole");
    assert_eq!(r.ground_rebuild_count(), 0);
    assert_eq!(r.item_count(), items, "no item was made for it");
    assert_eq!(
        r.scene_triangles_uploaded(),
        uploaded,
        "nothing was uploaded for it"
    );
    let moved = picture(&mut r);
    assert!(
        differing(&still, &moved) > 200,
        "the crate and its lid are drawn where they stand now"
    );

    // What a fresh streaming renderer's whole build of the same document draws.
    let mut fresh = WorldRenderer::new_for_stills(device, queue);
    fresh.set_streaming(settings).unwrap();
    fresh.set_view_point(at);
    assert_eq!(fresh.sync(&w, Some(&ground.field)), Vec::<String>::new());
    let whole = picture(&mut fresh);
    assert_eq!(
        differing(&moved, &whole),
        0,
        "the moved body draws as a streamed whole build draws"
    );
}
