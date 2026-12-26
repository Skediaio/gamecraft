//! The generated plants are kept from one whole build of the scene to the next: a build after
//! a change of what stands (an entity that comes, one that moves, one that goes) generates no
//! plant again, as a streamed scene keeps them between its parts. The first build generates
//! each recipe once, a recipe not seen before is generated when it comes, and the plants kept
//! draw what freshly generated ones do.
//!
//! Before, every whole build freed the cache and generated every plant of the world again:
//! Spoilbank's 560 standing plants were ten seconds of its 23-second build, and the window built
//! the scene whole whenever a vehicle moved (`docs/design/rendering.md`, "What a frame costs").
//!
//! The GPU tests skip without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, headless_gpu};
use gamecraft_world::{
    Component, EntityDraft, EntityId, Plant, Shape, ShapeKind, Terrain, TerrainLayer,
    TerrainSource, World,
};
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());

/// Six trees over a few metres: two species, six recipes.
const TREES: usize = 6;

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
    let mut world = World::new("plant cache", 1);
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

fn add(world: &mut World, name: &str, position: [f64; 3], component: Component) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position,
            components: vec![component],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The trees in a row 8 m apart, and a shed beside them: the ids of the trees.
fn scene(world: &mut World) -> Vec<EntityId> {
    let mut trees = Vec::new();
    for i in 0..TREES {
        let species = if i % 2 == 0 {
            "betula-pendula"
        } else {
            "quercus-robur"
        };
        trees.push(add(
            world,
            &format!("Tree {i}"),
            [8.0 * i as f64, 0.0, 0.0],
            Component::Plant(Plant {
                species: species.to_string(),
                seed: 10 + i as u64,
                growth: 1.0,
                leaf_density_per_m: None,
                felled: None,
            }),
        ));
    }
    add(
        world,
        "Shed",
        [4.0, 0.0, 14.0],
        Component::Shape(Shape {
            visible: true,
            kind: ShapeKind::Box,
            size: [6.0, 3.0, 5.0],
            color: [0.6, 0.6, 0.62],
            solid: true,
            ..Shape::default()
        }),
    );
    trees
}

fn view() -> Camera {
    Camera {
        position: [20.0, 9.0, 44.0],
        target: [20.0, 5.0, 4.0],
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
fn a_whole_build_after_a_change_generates_no_plant_again() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut w = earth();
    let trees = scene(&mut w);
    let mut r = WorldRenderer::new(device.clone(), queue.clone());

    // The first build generates each recipe once.
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    let first = r.plants_generated();
    assert_eq!(
        first, TREES as u64,
        "the first build generates every recipe once"
    );
    assert_eq!(r.rebuild_count(), 1);

    // An entity comes: the scene is built whole, and no plant is generated again.
    add(
        &mut w,
        "Barrel",
        [0.0, 0.0, 6.0],
        Component::Shape(Shape {
            visible: true,
            kind: ShapeKind::Box,
            size: [1.0, 1.0, 1.0],
            color: [0.8, 0.3, 0.1],
            solid: true,
            ..Shape::default()
        }),
    );
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(r.rebuild_count(), 2, "an entity that comes builds whole");
    assert_eq!(r.plants_generated(), first, "the plants were kept");

    // A tree moves: whole again, and still nothing generated.
    w.entity_mut(trees[0]).unwrap().position = [-8.0, 0.0, 0.0];
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(r.rebuild_count(), 3, "a plant that moves builds whole");
    assert_eq!(r.plants_generated(), first, "the plants were kept");

    // The same document again builds nothing.
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(r.rebuild_count(), 3);

    // A tree goes and one of a recipe not seen before comes: one plant is generated.
    w.remove_entity(trees[1]);
    add(
        &mut w,
        "Tree new",
        [60.0, 0.0, 0.0],
        Component::Plant(Plant {
            species: "quercus-robur".to_string(),
            seed: 99,
            growth: 1.0,
            leaf_density_per_m: None,
            felled: None,
        }),
    );
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(r.rebuild_count(), 4);
    assert_eq!(
        r.plants_generated(),
        first + 1,
        "only the recipe not seen before was generated"
    );

    // What the kept plants draw is what freshly generated ones do.
    let mut fresh = WorldRenderer::new(device, queue);
    assert_eq!(fresh.sync(&w, None), Vec::<String>::new());
    let (a, b) = (picture(&mut r), picture(&mut fresh));
    assert_eq!(
        differing(&a, &b),
        0,
        "the kept plants draw as freshly generated ones"
    );
}

/// A host's files in memory, shared by the renderers of a test.
#[derive(Clone, Default)]
struct Shelf(std::rc::Rc<std::cell::RefCell<std::collections::BTreeMap<String, Vec<u8>>>>);

impl gamecraft_render::FarLevelFiles for Shelf {
    fn load(&mut self, name: &str) -> Option<Vec<u8>> {
        self.0.borrow().get(name).cloned()
    }
    fn store(&mut self, name: &str, bytes: &[u8]) {
        self.0.borrow_mut().insert(name.to_string(), bytes.to_vec());
    }
    fn writable(&self) -> bool {
        true
    }
}

#[test]
fn a_host_that_keeps_plants_alone_is_handed_no_far_level_and_draws_the_same() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut world = earth();
    scene(&mut world);
    let shelf = Shelf::default();
    let open = || {
        let mut r = WorldRenderer::new(device.clone(), queue.clone());
        r.set_plant_files(Some(Box::new(shelf.clone())));
        assert_eq!(r.sync(&world, None), Vec::<String>::new());
        let drawn = picture(&mut r);
        (drawn, r.plant_cache_stats(), r.far_level_cache_stats())
    };
    let (grown, first, far) = open();
    assert_eq!((first.loaded, first.generated, first.written), (0, 12, 12));
    assert_eq!(far.written, 0);
    let (read, second, _) = open();
    assert_eq!(
        (second.loaded, second.generated, second.written),
        (12, 0, 0)
    );
    assert_eq!(differing(&grown, &read), 0);
    assert!(
        shelf
            .0
            .borrow()
            .keys()
            .all(|name| name.starts_with("plant_"))
    );
}
