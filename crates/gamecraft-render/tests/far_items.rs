//! What the far levels hold, item by item: as many far items as cells with something to draw,
//! one part per colour (and one per material of a model) and never none; one material per
//! colour for the whole world, near and far alike, however many cells show it, and none left
//! once nothing shows the colour any more. The GPU tests skip without an adapter (and fail
//! with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, PictureRequest, WorldRenderer, headless_gpu};
use gamecraft_world::{Component, EntityDraft, Model, Shape, ShapeKind, World};
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());

const CRATE: &[u8] = include_bytes!("../../../examples/assets-demo/assets/models/crate.glb");
const THREE_COLOURS: [[f32; 3]; 3] = [[0.6, 0.5, 0.4], [0.2, 0.7, 0.3], [0.8, 0.3, 0.2]];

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

/// A world without terrain (no ground plane: only the shapes' items).
fn world() -> World {
    World::new("far items", 1)
}

/// `n` solid boxes `spacing` metres apart over a square, 4 by 4 by 3 m, coloured in turn.
fn boxes(n: usize, spacing: f64, colours: &[[f32; 3]]) -> World {
    let mut w = world();
    let side = (n as f64).sqrt().round() as usize;
    for i in 0..n {
        w.add_entity(EntityDraft {
            name: format!("Box {i}"),
            position: [
                (i % side) as f64 * spacing,
                0.0,
                (i / side) as f64 * spacing,
            ],
            components: vec![Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [4.0, 3.0, 4.0],
                color: colours[i % colours.len()],
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    }
    w
}

#[test]
fn a_far_item_has_a_part_per_colour_and_never_none() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    // 64 cells, three colours in each.
    let mut w = boxes(1024, 32.0, &THREE_COLOURS);
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    let parts = r.far_parts();
    assert_eq!(parts.len(), 64, "one far item per cell: {parts:?}");
    assert!(
        parts.iter().all(|&n| n == 3),
        "a part per colour, none empty: {parts:?}"
    );
    // The boxes' own three items (one per colour) and the cells': nothing per colour per cell.
    assert_eq!(r.item_count(), 3 + 64 + 4, "{}", r.item_count());
    // No boxes: no far item left.
    let ids: Vec<_> = w.entities().map(|e| e.id).collect();
    for id in ids {
        w.remove_entity(id);
    }
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(r.far_parts(), Vec::<usize>::new(), "nothing is kept");
    assert_eq!(r.item_count(), 0, "{}", r.item_count());
}

#[test]
fn a_cell_of_models_and_shapes_has_one_part_per_colour_then_per_material() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    // One cell: four crates and boxes of two colours.
    let mut w = world();
    for i in 0..4 {
        w.add_entity(EntityDraft {
            name: format!("Crate {i}"),
            position: [10.0 + i as f64 * 6.0, 0.0, 20.0],
            components: vec![Component::Model(Model::of("models/crate.glb"))],
            ..EntityDraft::default()
        })
        .unwrap();
    }
    for (i, color) in [[0.8, 0.2, 0.2], [0.2, 0.2, 0.8]].into_iter().enumerate() {
        w.add_entity(EntityDraft {
            name: format!("Slab {i}"),
            position: [40.0 + i as f64 * 10.0, 0.0, 20.0],
            components: vec![Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [6.0, 1.0, 6.0],
                color,
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    }
    r.provide_asset("models/crate.glb", CRATE.to_vec());
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    // The crates' material and the two colours: three parts in one item, in one cell.
    assert_eq!(r.far_parts(), vec![3], "{:?}", r.far_parts());
    assert_eq!(r.colour_material_count(), 2);
    // The whole cell is one merged mesh set: seen from 500 m, its crates are in it (coarsest
    // level), the slabs too, and the crates' own item draws nothing.
    // Beyond the crates' own end (364 m), where the cell's merged mesh takes over.
    let p = r
        .render(&PictureRequest {
            width: 320,
            height: 240,
            camera: Camera {
                position: [20.0, 100.0, -700.0],
                target: [20.0, 0.0, 20.0],
                fov_y_deg: 60.0,
            },
            time_s: 0.0,
            exposure: None,
            shadow_filter: None,
        })
        .unwrap();
    assert_eq!(
        (p.stats.hlod.cells, p.stats.hlod.drawn),
        (1, 1),
        "{:?}",
        p.stats.hlod
    );
    assert!(p.stats.hlod.triangles > 2 * 12, "{:?}", p.stats.hlod);
    assert!(
        p.stats.models.iter().all(|m| m.drawn == 0),
        "{:?}",
        p.stats.models
    );
    assert!(p.problems.is_empty(), "{:?}", p.problems);
}

#[test]
fn a_colour_is_one_material_for_the_whole_world() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    assert_eq!(r.colour_material_count(), 0);
    // 64 cells of three colours.
    assert_eq!(
        r.sync(&boxes(1024, 32.0, &THREE_COLOURS), None),
        Vec::<String>::new()
    );
    assert_eq!(
        r.colour_material_count(),
        3,
        "three colours are three materials, not one per cell"
    );
    // Another world with the same three colours over four cells: nothing new.
    assert_eq!(
        r.sync(&boxes(64, 32.0, &THREE_COLOURS), None),
        Vec::<String>::new()
    );
    assert_eq!(r.colour_material_count(), 3);
    // One colour left: the other two are let go of.
    assert_eq!(
        r.sync(&boxes(64, 32.0, &[[0.6, 0.5, 0.4]]), None),
        Vec::<String>::new()
    );
    assert_eq!(r.colour_material_count(), 1);
    // No shapes at all: none.
    assert_eq!(r.sync(&world(), None), Vec::<String>::new());
    assert_eq!(r.colour_material_count(), 0);
}
