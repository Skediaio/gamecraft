//! An item in a slot of a container is not drawn, on a real GPU: the picture of a world with a
//! visible box that sits in a slot is the picture of the world without the box, and taking it
//! out of the slot draws it again. The GPU tests skip without an adapter (and fail with
//! `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, headless_gpu};
use gamecraft_world::{
    Component, Container, EntityDraft, Item, Shape, ShapeKind, Slot, Terrain, TerrainSource, World,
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

const CAMERA: Camera = Camera {
    position: [0.0, 2.0, 8.0],
    target: [0.0, 1.0, 0.0],
    fov_y_deg: 55.0,
};

fn picture(r: &mut WorldRenderer) -> Picture {
    r.render(&PictureRequest {
        width: 160,
        height: 120,
        camera: CAMERA,
        time_s: 0.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
}

#[test]
fn an_item_in_a_slot_is_not_drawn_and_out_of_it_it_is() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let mut world = World::new("yard", 1);
    let terrain = Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 14.0;
    let chest = world
        .add_entity(EntityDraft {
            name: "Chest".into(),
            position: [30.0, 0.0, 30.0],
            components: vec![Component::Container(Container {
                slots: vec![Slot::named("in")],
                ..Container::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    r.sync(&world, Some(&hf));
    let empty = picture(&mut r);
    let block = world
        .add_entity(EntityDraft {
            name: "Block".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [2.0, 2.0, 2.0],
                    visible: true,
                    ..Shape::default()
                }),
                Component::Item(Item::default()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    r.sync(&world, Some(&hf));
    let drawn = picture(&mut r);
    assert!(drawn.stats.forward_triangles > empty.stats.forward_triangles);
    assert_ne!(drawn.rgba, empty.rgba);
    // In the slot: the same picture as without the block.
    world.stow(block, chest, "in").unwrap();
    r.sync(&world, Some(&hf));
    let stowed = picture(&mut r);
    assert_eq!(
        stowed.stats.forward_triangles,
        empty.stats.forward_triangles
    );
    assert_eq!(stowed.rgba, empty.rgba);
    // Out of it: drawn again.
    assert!(world.unstow(block));
    r.sync(&world, Some(&hf));
    let back = picture(&mut r);
    assert_eq!(back.rgba, drawn.rgba);
}
