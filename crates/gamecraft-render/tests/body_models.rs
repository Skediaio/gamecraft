//! A body with a model moves without the scene being built again: a vehicle's model with its
//! wheels' nodes, its ring mount and what is mounted on its sockets, the lamp, the lit sign
//! and the badge hung under it, a crate that glows and the lid hung under it. Before, a body
//! that draws a model was built where it stood, so one vehicle that drove built the scene
//! whole at every frame (`tests/body_shapes.rs` did the same for the plain shapes).
//!
//! By count: 300 frames of driving build nothing, make no item, upload no triangle, and a
//! sync of them does not walk the world. By picture: a frame in which the bodies moved is, to
//! the pixel, the picture of a whole build of the same document: near with shadows, with the
//! wheels turned and the mount trained, far past the cells' far levels, from the driver's
//! seat in the first person, and with cells streamed. The pictures are written to
//! `out/body-models-*.png`.
//!
//! The GPU tests skip without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

#[path = "common/glb.rs"]
mod glb;
#[path = "common/moving.rs"]
mod moving;

use gamecraft_project::streaming::{DEFAULT_BUDGET_BYTES, StreamingSettings};
use gamecraft_render::{
    Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu,
};
use gamecraft_world::{Component, EntityDraft, HeightField, Model, World, entity_walks};
use moving::Yard;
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

/// Writes a picture to `out/` at the workspace root, or to `GAMECRAFT_OUT_DIR` when set.
fn save(name: &str, p: &Picture) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out"),
        std::path::PathBuf::from,
    );
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(name),
        encode_png(&p.rgba, p.width, p.height).unwrap(),
    )
    .unwrap();
}

fn picture(r: &mut WorldRenderer, camera: Camera) -> Picture {
    r.render(&PictureRequest {
        width: 480,
        height: 270,
        camera,
        time_s: 0.0,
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

/// A camera 9 m off the point `at` on the ground, from the south-east and above.
fn near(at: [f64; 2]) -> Camera {
    Camera {
        position: [at[0] + 7.0, 4.5, at[1] + 8.0],
        target: [at[0] + 1.0, 0.8, at[1] - 1.0],
        fov_y_deg: 55.0,
    }
}

/// What the scene holds on the GPU: a change of any is a build of something.
fn held(r: &WorldRenderer) -> (u64, u64, usize, u64) {
    (
        r.rebuild_count(),
        r.ground_rebuild_count(),
        r.item_count(),
        r.scene_triangles_uploaded(),
    )
}

/// `r` synced with `world` follows; `whole` forgets the world and builds it whole. The two
/// pictures from `camera` must be one picture; it is written as `name`.
fn same_as_a_whole_build(
    r: &mut WorldRenderer,
    whole: &mut WorldRenderer,
    world: &World,
    field: Option<&HeightField>,
    camera: Camera,
    name: &str,
) -> Picture {
    assert_eq!(r.sync(world, field), Vec::<String>::new());
    let moved = picture(r, camera);
    whole.release_world();
    let builds = whole.rebuild_count();
    assert_eq!(whole.sync(world, field), Vec::<String>::new());
    assert_eq!(whole.rebuild_count(), builds + 1, "{name}: the other builds whole");
    let built = picture(whole, camera);
    save(&format!("body-models-{name}.png"), &moved);
    if differing(&moved, &built) != 0 {
        save(&format!("body-models-{name}-whole.png"), &built);
    }
    assert_eq!(
        differing(&moved, &built),
        0,
        "{name}: the moved bodies draw as a whole build of the same document draws"
    );
    moved
}

/// A town for the count: `n` houses in a grid round the yard, 12 m apart.
fn town(world: &mut World, n: usize) {
    let side = (n as f64).sqrt().ceil() as usize;
    for i in 0..n {
        world
            .add_entity(EntityDraft {
                position: [
                    40.0 + (i % side) as f64 * 12.0,
                    0.0,
                    40.0 + (i / side) as f64 * 12.0,
                ],
                components: vec![Component::Model(Model::of(moving::HOUSE))],
                ..EntityDraft::default()
            })
            .unwrap();
    }
}

/// The car's place and turn at step `i` of a drive round a ring of 12 m.
fn ring(i: usize) -> ([f64; 2], f64) {
    let angle = i as f64 * 0.02;
    (
        [12.0 * angle.cos() - 12.0, -12.0 * angle.sin()],
        angle.to_degrees(),
    )
}

#[test]
fn a_driving_vehicle_builds_nothing_over_300_frames() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    // No plain shape in this world, so that a sync's walks of the world are the models' own.
    let mut world = moving::earth(512.0, 8.0);
    let yard = moving::yard(&mut world, [0.0, 0.0]);
    town(&mut world, 400);
    let wall = world
        .entities()
        .find(|e| e.name == "Wall")
        .map(|e| e.id)
        .unwrap();
    world.remove_entity(wall).unwrap();
    let field = world.terrain.as_ref().unwrap().build().unwrap();
    let mut r = WorldRenderer::new_for_stills(device, queue);
    moving::provide(&mut r);
    assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
    let camera = near([0.0, 0.0]);
    r.advance(camera, 0.0).unwrap();
    let before = held(&r);
    assert_eq!(before.0, 1, "the first sync builds the scene");

    let mut lists = Vec::new();
    let mut walks = Vec::new();
    for i in 1..=300 {
        let (at, yaw) = ring(i);
        moving::drive(&mut world, &yard, at, yaw, 0.0);
        if i % 3 == 0 {
            moving::push(&mut world, &yard, [5.0 + i as f64 * 0.01, -3.0], i as f64);
        }
        r.set_wheels(moving::wheels(&yard, i as f64 * 20.0, 8.0));
        r.set_mounts(moving::mounts(&yard, i as f64));
        let (given, walked) = (r.instance_lists(), entity_walks());
        assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
        walks.push(entity_walks() - walked);
        r.advance(camera, i as f64 / 60.0).unwrap();
        lists.push(r.instance_lists() - given);
        assert_eq!(
            held(&r),
            before,
            "frame {i}: builds of the scene, builds of the ground, items, triangles uploaded"
        );
    }
    println!(
        "COUNT 300 frames of driving: scene builds {}, instance lists given per frame {:?} to \
         {:?}, walks of the world per sync {:?} to {:?}",
        r.rebuild_count() - before.0,
        lists.iter().min().unwrap(),
        lists.iter().max().unwrap(),
        walks.iter().min().unwrap(),
        walks.iter().max().unwrap(),
    );
    assert_eq!(
        walks.iter().max(),
        Some(&0),
        "a sync in which only bodies moved does not walk the world"
    );
    // What a frame gives the renderer is in proportion to what moved: the lists of the car's
    // own rows, its wheels' and its mount's nodes, the crate's and the lids', never the town's.
    assert!(
        lists.iter().all(|&n| n <= 40),
        "the lists a frame gives are those of what moved: {:?}",
        lists.iter().max()
    );

    // A scene that really changes is still built: another model on the crate, and a body
    // that goes.
    for c in world.entity_mut(yard.crate_).unwrap().components.iter_mut() {
        if let Component::Model(m) = c {
            m.asset = moving::LID.into();
        }
    }
    assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
    assert_eq!(
        r.rebuild_count(),
        before.0 + 1,
        "another model is another scene"
    );
    world.remove_entity(yard.spare_lid).unwrap();
    assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
    assert_eq!(r.rebuild_count(), before.0 + 2, "an entity that goes builds");
}

#[test]
fn a_frame_in_which_bodies_with_models_moved_is_the_picture_of_a_whole_build() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    // 2 km of earth: the cells beyond 300 m draw their far levels.
    let mut world = moving::earth(2048.0, 32.0);
    let yard: Yard = moving::yard(&mut world, [0.0, 0.0]);
    let ground = world.build_ground().unwrap().unwrap();
    let field = Some(&*ground.field);
    let mut r = WorldRenderer::new_for_stills(device.clone(), queue.clone());
    let mut whole = WorldRenderer::new_for_stills(device, queue);
    moving::provide(&mut r);
    moving::provide(&mut whole);

    // At rest.
    let rest = same_as_a_whole_build(&mut r, &mut whole, &world, field, near([0.0, 0.0]), "rest");
    let before = held(&r);

    // Near, with shadows: the car drove 3 m and turned, the crate was pushed.
    moving::drive(&mut world, &yard, [-2.0, -2.5], 35.0, 0.0);
    moving::push(&mut world, &yard, [4.0, -1.0], 60.0);
    let near_moved =
        same_as_a_whole_build(&mut r, &mut whole, &world, field, near([0.0, 0.0]), "near");
    assert_eq!(held(&r), before, "near: nothing was built for the move");
    assert!(
        differing(&rest, &near_moved) > 400,
        "the car and the crate are drawn where they stand now"
    );

    // The wheels turned and sprung, the mount trained, the car on a slope.
    moving::drive(&mut world, &yard, [-3.0, -4.0], 50.0, 6.0);
    for renderer in [&mut r, &mut whole] {
        renderer.set_wheels(moving::wheels(&yard, 130.0, 20.0));
        renderer.set_mounts(moving::mounts(&yard, 70.0));
    }
    let posed = same_as_a_whole_build(&mut r, &mut whole, &world, field, near([0.0, 0.0]), "posed");
    assert_eq!(held(&r), before, "posed: nothing was built for the move");
    assert!(differing(&near_moved, &posed) > 200);

    // From the driver's seat, in the first person: the driver's own body is left out, the
    // car's nose and its mount are in front of the eye.
    for renderer in [&mut r, &mut whole] {
        renderer.set_hidden_character(Some(yard.driver));
    }
    moving::drive(&mut world, &yard, [-5.0, -7.0], 90.0, 0.0);
    let seat = moving::seat_in_world([-5.0, -7.0], 90.0);
    // Turned 90 degrees to the left, the car's forward is -X.
    let eye = Camera {
        position: [seat[0], seat[1] + 1.2, seat[2]],
        target: [seat[0] - 10.0, seat[1] + 0.6, seat[2]],
        fov_y_deg: 70.0,
    };
    let driver = same_as_a_whole_build(&mut r, &mut whole, &world, field, eye, "driver-seat");
    assert_eq!(held(&r), before, "driver's seat: nothing was built for the move");
    let lit = driver
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[2] > p[0].saturating_add(40) || p[0] > p[1].saturating_add(60))
        .count();
    assert!(lit > 50, "the mount's ring or barrel is in the driver's view: {lit}");
    for renderer in [&mut r, &mut whole] {
        renderer.set_hidden_character(None);
    }

    // Far: seen from 900 m through a narrow lens, past where the cells' far levels take over.
    moving::drive(&mut world, &yard, [6.0, 2.0], 120.0, 0.0);
    let far = Camera {
        position: [0.0, 40.0, 900.0],
        target: [0.0, 1.0, 0.0],
        fov_y_deg: 3.0,
    };
    let far_a = same_as_a_whole_build(&mut r, &mut whole, &world, field, far, "far");
    moving::drive(&mut world, &yard, [-8.0, 6.0], 200.0, 0.0);
    let far_b = same_as_a_whole_build(&mut r, &mut whole, &world, field, far, "far-moved");
    assert_eq!(held(&r), before, "far: nothing was built for the moves");
    assert!(
        differing(&far_a, &far_b) > 30,
        "the car is drawn from afar, where it stands: {}",
        differing(&far_a, &far_b)
    );
    assert!(
        far_b.stats.hlod.drawn > 0,
        "the far picture draws cells at their far level: {:?}",
        far_b.stats.hlod
    );
    // A body that came to rest is in no cell's far level either: the same document again
    // gives the same picture and builds nothing.
    let far_c = same_as_a_whole_build(&mut r, &mut whole, &world, field, far, "far-rest");
    assert_eq!(differing(&far_b, &far_c), 0);
    assert_eq!(held(&r), before);

    // With cells streamed: the scene is in parts, the bodies whole over the view.
    let settings = StreamingSettings {
        radius_m: 120.0,
        band_m: 0.0,
        cells_per_frame: 4,
        budget_bytes: DEFAULT_BUDGET_BYTES,
        cell_m: 64.0,
        memory_bytes: None,
        frustum_far_m: None,
    };
    let camera = near([0.0, 0.0]);
    for renderer in [&mut r, &mut whole] {
        renderer.set_streaming(settings).unwrap();
        renderer.set_view_point(camera.position);
    }
    moving::drive(&mut world, &yard, [0.0, 0.0], 0.0, 0.0);
    let streamed_rest =
        same_as_a_whole_build(&mut r, &mut whole, &world, field, camera, "streamed-rest");
    assert!(streamed_rest.stats.streaming.on, "the cells are streamed");
    let streamed = held(&r);
    moving::drive(&mut world, &yard, [-2.0, -2.5], 35.0, 0.0);
    moving::push(&mut world, &yard, [3.0, 1.0], 20.0);
    for renderer in [&mut r, &mut whole] {
        renderer.set_view_point(camera.position);
    }
    let streamed_moved =
        same_as_a_whole_build(&mut r, &mut whole, &world, field, camera, "streamed");
    assert_eq!(
        held(&r),
        streamed,
        "streamed: no part was built, no item made, nothing uploaded"
    );
    assert!(differing(&streamed_rest, &streamed_moved) > 400);
}
