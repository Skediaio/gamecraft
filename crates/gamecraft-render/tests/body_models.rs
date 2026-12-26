//! A body with a model moves without the scene being built again: a vehicle's model with its
//! wheels' nodes, its ring mount and what is mounted on its sockets, the lamp, the lit sign
//! and the badge hung under it, a crate that glows and the lid hung under it. Before, a body
//! that draws a model was built where it stood, so one vehicle that drove built the scene
//! whole at every frame (`tests/body_shapes.rs` did the same for the plain shapes).
//!
//! By count: 300 frames of driving build nothing, make no item, upload no triangle, and a
//! sync of them does not walk the world; parked, the vehicle writes nothing, and a part the
//! simulation moves (a wheel, a hub, a mount's ring and cradle) is written only where its
//! place changed. By picture: a frame in which the bodies moved is, to the pixel, the
//! picture of a whole build of the same document: near with shadows, with the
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

#[allow(dead_code)]
#[path = "common/glb.rs"]
mod glb;
#[path = "common/moving.rs"]
mod moving;

use gamecraft_project::streaming::{DEFAULT_BUDGET_BYTES, StreamingSettings};
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::{Component, EntityDraft, HeightField, Model, World, entity_walks};
use moving::Yard;
use std::collections::BTreeMap;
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

/// A picture from `camera`; from the far camera ([`FAR_EYE_M`] up) twice as large, so that
/// what is 700 m away is more than a pixel.
fn picture(r: &mut WorldRenderer, camera: Camera) -> Picture {
    let (width, height) = if camera.position[1] >= FAR_EYE_M {
        (960, 540)
    } else {
        (480, 270)
    };
    r.render(&PictureRequest {
        width,
        height,
        camera,
        time_s: 0.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
}

/// How high the far camera stands, metres.
const FAR_EYE_M: f64 = 40.0;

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

/// A camera 8 m off the yard at `at`, from the south-east and above.
fn near(at: [f64; 2]) -> Camera {
    Camera {
        position: [at[0] + 4.5, 3.5, at[1] + 4.5],
        target: [at[0] - 1.0, 0.8, at[1] - 2.5],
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
    let (moved, problems) = as_a_whole_build(r, whole, world, field, camera, name);
    assert_eq!(problems, Vec::<String>::new(), "{name}");
    moved
}

/// [`same_as_a_whole_build`] for a world of which a file may not have come yet: with the
/// picture, what the syncs said is wrong, which is the same for both.
fn as_a_whole_build(
    r: &mut WorldRenderer,
    whole: &mut WorldRenderer,
    world: &World,
    field: Option<&HeightField>,
    camera: Camera,
    name: &str,
) -> (Picture, Vec<String>) {
    let problems = r.sync(world, field);
    let moved = picture(r, camera);
    whole.release_world();
    let builds = whole.rebuild_count();
    assert_eq!(whole.sync(world, field), problems, "{name}");
    assert_eq!(
        whole.rebuild_count(),
        builds + 1,
        "{name}: the other builds whole"
    );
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
    (moved, problems)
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
    let mut moves = Vec::new();
    let as_moves = r.instance_list_moves();
    for i in 1..=300 {
        let (at, yaw) = ring(i);
        moving::drive(&mut world, &yard, at, yaw, 0.0);
        if i % 3 == 0 {
            moving::push(&mut world, &yard, [5.0 + i as f64 * 0.01, -3.0], i as f64);
        }
        r.set_wheels(moving::wheels(&yard, i as f64 * 20.0, 8.0));
        r.set_mounts(moving::mounts(&yard, i as f64));
        let (given, walked, placed) = (r.instance_lists(), entity_walks(), r.model_moves());
        assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
        walks.push(entity_walks() - walked);
        moves.push(r.model_moves() - placed);
        r.advance(camera, i as f64 / 60.0).unwrap();
        lists.push(r.instance_lists() - given);
        assert_eq!(
            held(&r),
            before,
            "frame {i}: builds of the scene, builds of the ground, items, triangles uploaded"
        );
    }
    println!(
        "COUNT 300 frames of driving: scene builds {}, instance lists given whole {} in all, \
         as a move {}, per frame whole {:?} to {:?}, instances of models placed again per frame {:?} to {:?}, walks of \
         the world per sync {:?} to {:?}",
        r.rebuild_count() - before.0,
        lists.iter().sum::<u64>(),
        r.instance_list_moves() - as_moves,
        lists.iter().min().unwrap(),
        lists.iter().max().unwrap(),
        moves.iter().min().unwrap(),
        moves.iter().max().unwrap(),
        walks.iter().min().unwrap(),
        walks.iter().max().unwrap(),
    );
    // The car's own model and the rack on its socket at every frame; the crate and its lid
    // with them at every third.
    assert_eq!(moves.iter().min(), Some(&2), "the car and its rack");
    assert_eq!(moves.iter().max(), Some(&4), "and the crate and its lid");
    assert_eq!(
        walks.iter().max(),
        Some(&0),
        "a sync in which only bodies moved does not walk the world"
    );
    // What a frame gives the renderer is in proportion to what moved. The car, its rack,
    // its wheels, its mount and its driver are written where they are; what left its ground
    // cell has its list given as a move (since 2026-12-25), and no list is given whole.
    // Before 2026-12-24 every frame gave 25 to 27 whole.
    assert_eq!(
        lists.iter().sum::<u64>(),
        0,
        "no list is given whole while the car drives: {lists:?}"
    );
    assert!(
        r.instance_list_moves() > as_moves,
        "what left its cell on the ring had its list given as a move"
    );

    // After the drive: the driver gets out and stands beside the car, and the car is parked.
    // Nothing is built in the frame he gets out, nor in the 120 frames after: with the world
    // at rest no list is given and nothing is written. The parts the simulation moves stand
    // away from the file's rest here (the springs are pressed in, the ring is turned, the
    // cradle raised): each is written where its place changed and nowhere else, as the car's
    // own model is (since 2026-12-26). Before, every frame put the ten back at the rest and
    // wrote them where they were, moved or not: 600 instances in 60 frames, a fault that was
    // recorded here as it was (`docs/decisions.md`, 2026-12-25). (A play test saw a build a
    // frame for 25 s after a drive, when a body that moved was a build.)
    let (at, yaw) = ring(300);
    let parked = (r.rebuild_count(), held(&r));
    let beside = moving::seat_in_world([at[0] + 2.5, at[1]], yaw);
    let driver = world.entity_mut(yard.driver).unwrap();
    driver.position = [beside[0], 0.0, beside[2]];
    assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
    r.advance(camera, 301.0 / 60.0).unwrap();
    assert_eq!(r.rebuild_count(), parked.0, "getting out builds nothing");
    let given = |r: &WorldRenderer| {
        (
            r.rebuild_count(),
            r.instance_lists(),
            r.instance_list_moves(),
            r.instance_writes(),
        )
    };
    let rest = given(&r);
    for i in 302..=361 {
        assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
        r.advance(camera, i as f64 / 60.0).unwrap();
    }
    let parked_60 = given(&r);
    assert_eq!(
        parked_60, rest,
        "60 frames at rest: builds, lists whole, lists as a move, instances written"
    );
    println!(
        "COUNT parked after the drive, the driver out: 60 frames at rest built nothing, gave no \
         list and wrote {} instances",
        parked_60.3 - rest.3
    );

    // A part that starts to move is written at once, and only the parts whose place changed:
    // the wheels roll on (four: a hub is turned with its wheel and never spun), then the
    // mount trains (the ring and the cradle: two), and the same said again writes nothing.
    let (rolled, trained) = (
        moving::wheels(&yard, 600.0 * 20.0 + 40.0, 8.0),
        moving::mounts(&yard, 305.0),
    );
    let said = |r: &mut WorldRenderer, i: usize| {
        let before = r.instance_writes();
        assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
        r.advance(camera, (362 + i) as f64 / 60.0).unwrap();
        r.instance_writes() - before
    };
    r.set_wheels(rolled.clone());
    assert_eq!(
        said(&mut r, 0),
        4,
        "the wheels that roll on are written where they are; the hubs, the ring and the cradle \
         stand"
    );
    r.set_mounts(trained.clone());
    assert_eq!(
        said(&mut r, 1),
        2,
        "the ring and the cradle that train are written where they are; the wheels and the \
         hubs stand"
    );
    r.set_wheels(rolled);
    r.set_mounts(trained);
    assert_eq!(said(&mut r, 2), 0, "the same said again writes nothing");
    assert_eq!(held(&r), parked.1, "and nothing was built or uploaded");
    let posed = given(&r);

    // A body that never quite comes to rest (it settles by a millimetre a frame) has its
    // instances written, and its ten parts with them at once where it stands now: the car
    // put elsewhere is drawn with its wheels turned and sprung and its mount trained.
    let mut per_frame = Vec::new();
    for i in 365..=424 {
        let settle = 0.001 * (i % 2) as f64;
        moving::drive_empty(&mut world, &yard, [at[0] + settle, at[1]], yaw, 0.0);
        let before = r.instance_writes();
        assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
        r.advance(camera, i as f64 / 60.0).unwrap();
        per_frame.push(r.instance_writes() - before);
    }
    let settling = given(&r);
    println!(
        "COUNT parked after the drive, the driver out: a part that starts to move wrote 4, then \
         2, then 0 instances; 60 frames of a body settling by 1 mm: builds {}, lists whole {}, \
         as a move {}, instances written {} ({} to {} a frame)",
        settling.0 - posed.0,
        settling.1 - posed.1,
        settling.2 - posed.2,
        settling.3 - posed.3,
        per_frame.iter().min().unwrap(),
        per_frame.iter().max().unwrap(),
    );
    assert_eq!(
        (settling.0, settling.1, settling.2),
        (posed.0, posed.1, posed.2),
        "a body that settles builds nothing and gives no list"
    );
    assert!(
        per_frame.iter().all(|n| *n >= 10),
        "the car that settles takes its ten parts with it at every frame, beside its own \
         instances: {per_frame:?}"
    );
    assert_eq!(held(&r), parked.1, "and nothing was built or uploaded");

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
    assert_eq!(
        r.rebuild_count(),
        before.0 + 2,
        "an entity that goes builds"
    );

    // A moved instance costs one instance. One vehicle, then ten, each moving, turning,
    // rolling its wheels and training its mount within the renderer's ground cell (8 m) it
    // stands in the middle of: not one list is given whole, so every list that stands still
    // keeps its bounds and its shadow caches; each instance that moved is written where it
    // is, and ten vehicles write ten times what one does. (Nobody sits in them: a character
    // that moves gives its group's lists whole, which is not this change.)
    let mut written = Vec::new();
    for vehicles in [1_usize, 10] {
        let mut world = moving::earth(512.0, 8.0);
        let centre = |k: usize| [16.0 * k as f64 + 4.0, 20.0];
        let yards: Vec<Yard> = (0..vehicles)
            .map(|k| moving::yard(&mut world, centre(k)))
            .collect();
        for yard in &yards {
            world.remove_entity(yard.driver).unwrap();
        }
        town(&mut world, 400);
        let field = world.terrain.as_ref().unwrap().build().unwrap();
        r.release_world();
        assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
        let mut nudge = |r: &mut WorldRenderer, j: usize| {
            let (mut wheels, mut mounts) = (BTreeMap::new(), BTreeMap::new());
            for (k, yard) in yards.iter().enumerate() {
                let [x, z] = centre(k);
                let at = [x + 0.02 * j as f64, z - 0.015 * j as f64];
                moving::drive_empty(&mut world, yard, at, 3.0 * j as f64, 0.0);
                wheels.extend(moving::wheels(yard, j as f64 * 20.0, 5.0));
                mounts.extend(moving::mounts(yard, j as f64));
            }
            r.set_wheels(wheels);
            r.set_mounts(mounts);
            let walked = entity_walks();
            assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
            r.advance(camera, j as f64 / 60.0).unwrap();
            assert_eq!(
                entity_walks(),
                walked,
                "neither the sync nor the frame walks the world"
            );
        };
        nudge(&mut r, 1);
        let start = (held(&r), r.instance_lists(), r.instance_writes());
        let mut per_frame = Vec::new();
        for j in 2..=31 {
            let writes = r.instance_writes();
            nudge(&mut r, j);
            per_frame.push(r.instance_writes() - writes);
        }
        println!(
            "COUNT {vehicles} vehicles moving within their ground cells, 30 frames: lists \
             given whole {}, instances written in place per frame {:?} to {:?}",
            r.instance_lists() - start.1,
            per_frame.iter().min().unwrap(),
            per_frame.iter().max().unwrap(),
        );
        assert_eq!(held(&r), start.0, "{vehicles} vehicles: nothing is built");
        assert_eq!(
            r.instance_lists(),
            start.1,
            "{vehicles} vehicles: no list is given whole"
        );
        assert!(per_frame[0] > 0, "what moved is written");
        assert!(
            per_frame.iter().all(|n| *n == per_frame[0]),
            "the same instances move at every frame: {per_frame:?}"
        );
        written.push(per_frame[0]);
    }
    assert_eq!(
        written[1],
        10 * written[0],
        "ten vehicles cost ten times one, whatever stands round them"
    );

    // A scene built again costs a frame no more. The same world built 30 times: the renderer
    // holds the items of one build, and a picture's walks look at as many item slots after
    // the thirtieth build as after the first. (They looked at every slot there ever was: a
    // play test's frames took 1.9 ms to encode after 53 builds and 12.5 ms after 724.)
    let mut world = moving::earth(512.0, 8.0);
    moving::yard(&mut world, [0.0, 0.0]);
    town(&mut world, 400);
    let field = world.terrain.as_ref().unwrap().build().unwrap();
    let builds = r.rebuild_count();
    let mut after = Vec::new();
    for build in 1..=30 {
        r.release_world();
        assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
        if [1, 15, 30].contains(&build) {
            picture(&mut r, camera);
            after.push((r.item_count(), r.item_slots_walked()));
        }
    }
    assert_eq!(r.rebuild_count(), builds + 30, "thirty builds");
    println!(
        "COUNT the same world built 1, 15 and 30 times: items held and item slots walked a picture {after:?}"
    );
    assert!(after[0].1 > 0, "a picture walks its items");
    assert_eq!(
        (after[1], after[2]),
        (after[0], after[0]),
        "items held and item slots walked after 15 and 30 builds, as after one"
    );
}

#[test]
fn a_frame_in_which_bodies_with_models_moved_is_the_picture_of_a_whole_build() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    // 2 km of earth: the cells beyond 300 m draw their far levels.
    let mut world = moving::earth(2048.0, 32.0);
    let yard: Yard = moving::yard(&mut world, [0.0, 0.0]);
    // The house ends at 400 m, so its cell's far level takes over well before the far camera
    // (a cell's merged mesh takes over where the last of its own items ends).
    let house = world
        .entities()
        .find(|e| e.name == "House")
        .map(|e| e.id)
        .unwrap();
    for c in &mut world.entity_mut(house).unwrap().components {
        if let Component::Model(m) = c {
            m.draw_distance_m = Some(400.0);
        }
    }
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

    // Within a ground cell of the renderer (8 m): the car in the middle of one, then moved
    // and turned a little with its wheels and its mount. Each instance that moved is written
    // where it is, and the models' and the wheels' lists are not given again; the picture
    // is still a whole build's. (The driver moves with it: a character's lists are given
    // whole, as before.)
    let middle = [4.0, -12.0];
    moving::drive(&mut world, &yard, middle, 90.0, 0.0);
    let centred = same_as_a_whole_build(&mut r, &mut whole, &world, field, near(middle), "centred");
    moving::drive(&mut world, &yard, [4.3, -11.8], 97.0, 0.0);
    for renderer in [&mut r, &mut whole] {
        renderer.set_wheels(moving::wheels(&yard, 150.0, 12.0));
        renderer.set_mounts(moving::mounts(&yard, 80.0));
    }
    let writes = r.instance_writes();
    let nudged = same_as_a_whole_build(&mut r, &mut whole, &world, field, near(middle), "nudged");
    assert_eq!(held(&r), before, "nudged: nothing was built for the move");
    assert!(
        r.instance_writes() >= writes + 10,
        "the car, its rack, its wheels and its mount are written where they are: {}",
        r.instance_writes() - writes
    );
    assert!(differing(&centred, &nudged) > 100);

    // From the driver's seat, in the first person: the driver's own body is left out, the
    // car's nose is in front of the eye.
    for renderer in [&mut r, &mut whole] {
        renderer.set_hidden_character(Some(yard.driver));
    }
    moving::drive(&mut world, &yard, [6.0, -8.0], 90.0, 0.0);
    let seat = moving::seat_in_world([6.0, -8.0], 90.0);
    // Turned 90 degrees to the left, the car's forward is -X.
    let eye = Camera {
        position: [seat[0], seat[1] + 1.0, seat[2]],
        target: [seat[0] - 10.0, seat[1] + 0.6, seat[2]],
        fov_y_deg: 70.0,
    };
    let driver = same_as_a_whole_build(&mut r, &mut whole, &world, field, eye, "driver-seat");
    assert_eq!(
        held(&r),
        before,
        "driver's seat: nothing was built for the move"
    );
    // The car's grey nose fills the foot of the view (the earth is brown: more red than blue).
    let nose = driver
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .skip((driver.width * driver.height * 2 / 3) as usize)
        .filter(|p| p[0].abs_diff(p[1]) < 25 && p[0] < p[2].saturating_add(12))
        .count();
    assert!(
        nose > 300,
        "the car's nose is under the driver's eye: {nose}"
    );
    for renderer in [&mut r, &mut whole] {
        renderer.set_hidden_character(None);
    }

    // Far: seen from 700 m, past where the cells' far levels take over, through the lens
    // the distances of detail are said for (a narrower one puts them all off).
    moving::drive(&mut world, &yard, [6.0, 2.0], 120.0, 0.0);
    let far = Camera {
        position: [0.0, FAR_EYE_M, 700.0],
        target: [0.0, 1.0, 0.0],
        fov_y_deg: 60.0,
    };
    let far_a = same_as_a_whole_build(&mut r, &mut whole, &world, field, far, "far");
    moving::drive(&mut world, &yard, [-30.0, 20.0], 200.0, 0.0);
    let far_b = same_as_a_whole_build(&mut r, &mut whole, &world, field, far, "far-moved");
    assert_eq!(held(&r), before, "far: nothing was built for the moves");
    assert!(
        differing(&far_a, &far_b) > 3,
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
    // The one picture that changed with this (`docs/decisions.md`, 2026-12-23): before, a
    // body with a model took part in its cell's far level as what stands still does, so the
    // merged mesh drew it beyond its own draw distance. The yard without the car, once with
    // the crate a body and once with the same crate standing still, shows both.
    let mut body = world.clone();
    body.remove_entity(yard.driver).unwrap();
    body.remove_entity(yard.car).unwrap();
    let mut still = body.clone();
    still
        .entity_mut(yard.crate_)
        .unwrap()
        .components
        .retain(|c| !matches!(c, Component::Body(_)));
    whole.release_world();
    assert_eq!(whole.sync(&body, field), Vec::<String>::new());
    let as_now = picture(&mut whole, far);
    save("body-models-far-crate-a-body.png", &as_now);
    whole.release_world();
    assert_eq!(whole.sync(&still, field), Vec::<String>::new());
    let as_before = picture(&mut whole, far);
    save("body-models-far-crate-still.png", &as_before);
    let changed = differing(&as_now, &as_before);
    println!(
        "FAR the crate a body (in no far level) against the crate still (in its cell's): \
         {changed} pixels differ; far levels drawn {:?} and {:?}",
        as_now.stats.hlod, as_before.stats.hlod
    );
    assert!(
        changed < 400,
        "only the crate, past its own draw distance, differs: {changed}"
    );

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

/// What hangs under a wheel's node without a name the simulation knows (a rim) goes with the
/// wheel, and the wheel with the body, without a build.
#[test]
fn a_part_under_a_wheel_follows_a_moving_body() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut world = moving::earth(512.0, 8.0);
    let yard = moving::yard(&mut world, [0.0, 0.0]);
    let ground = world.build_ground().unwrap().unwrap();
    let field = Some(&*ground.field);
    let mut r = WorldRenderer::new_for_stills(device.clone(), queue.clone());
    let mut whole = WorldRenderer::new_for_stills(device.clone(), queue.clone());
    let mut bare = WorldRenderer::new_for_stills(device, queue);
    for renderer in [&mut r, &mut whole, &mut bare] {
        moving::provide(renderer);
    }
    for renderer in [&mut r, &mut whole] {
        renderer.provide_asset(moving::CAR, moving::car_with_rims_glb());
    }
    let camera = near([0.0, 0.0]);
    same_as_a_whole_build(&mut r, &mut whole, &world, field, camera, "rims-rest");
    let before = held(&r);
    let mut last: Option<Picture> = None;
    for (name, at, yaw, rolled) in [
        ("rims-driven", [-1.0, -1.5], 20.0, 40.0),
        ("rims-on", [-2.0, -2.5], 35.0, 130.0),
    ] {
        moving::drive(&mut world, &yard, at, yaw, 0.0);
        for renderer in [&mut r, &mut whole, &mut bare] {
            renderer.set_wheels(moving::wheels(&yard, rolled, 15.0));
        }
        let moved = same_as_a_whole_build(&mut r, &mut whole, &world, field, camera, name);
        assert_eq!(held(&r), before, "{name}: nothing was built for the move");
        // The rims are in the picture: a car without them is another one.
        assert_eq!(bare.sync(&world, field), Vec::<String>::new());
        let without = picture(&mut bare, camera);
        assert!(
            differing(&moved, &without) > 30,
            "{name}: the rims are drawn on the car where it is now: {}",
            differing(&moved, &without)
        );
        if let Some(last) = &last {
            assert!(differing(last, &moved) > 200, "{name}: the car moved");
        }
        last = Some(moved);
    }
}

/// A model that comes while its body moves: the box that stands in for it follows, the
/// arrival builds once, and from then on the model follows as one that was there at first.
#[test]
fn a_model_that_arrives_late_follows_a_moving_body() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut world = moving::earth(512.0, 8.0);
    let yard = moving::yard(&mut world, [0.0, 0.0]);
    let ground = world.build_ground().unwrap().unwrap();
    let field = Some(&*ground.field);
    let mut r = WorldRenderer::new_for_stills(device.clone(), queue.clone());
    let mut whole = WorldRenderer::new_for_stills(device, queue);
    for renderer in [&mut r, &mut whole] {
        moving::provide_early(renderer);
    }
    let camera = near([0.0, 0.0]);
    let (_, problems) = as_a_whole_build(&mut r, &mut whole, &world, field, camera, "late-missing");
    assert!(!problems.is_empty(), "two files have not come");
    let missing = held(&r);
    moving::drive(&mut world, &yard, [-1.0, -1.5], 20.0, 0.0);
    moving::push(&mut world, &yard, [4.0, -2.0], 30.0);
    let (stand_ins, _) =
        as_a_whole_build(&mut r, &mut whole, &world, field, camera, "late-stand-ins");
    assert_eq!(held(&r), missing, "the boxes that stand in follow unbuilt");

    // The files come in a frame in which the bodies move on.
    for renderer in [&mut r, &mut whole] {
        moving::provide_late(renderer);
    }
    moving::drive(&mut world, &yard, [-1.5, -2.0], 28.0, 0.0);
    moving::push(&mut world, &yard, [3.8, -1.6], 45.0);
    let came = same_as_a_whole_build(&mut r, &mut whole, &world, field, camera, "late-came");
    assert!(differing(&stand_ins, &came) > 200);
    let after = held(&r);
    assert_eq!(after.0, missing.0 + 1, "the arrival builds the scene once");

    moving::drive(&mut world, &yard, [-2.0, -2.5], 35.0, 0.0);
    moving::push(&mut world, &yard, [3.5, -1.0], 60.0);
    let placed = r.model_moves();
    let on = same_as_a_whole_build(&mut r, &mut whole, &world, field, camera, "late-moved");
    assert_eq!(held(&r), after, "nothing was built for the move");
    assert_eq!(
        r.model_moves() - placed,
        4,
        "the car, its late rack, the late crate and its lid"
    );
    assert!(differing(&came, &on) > 200);
}

/// A vehicle that drives, stops and drives on: at every step the picture is a whole build's,
/// to the pixel. The pictures are written to `out/parked-wheels-<step>.png`, so that the
/// pictures of two versions of the renderer are compared by them.
#[test]
fn a_vehicle_that_drives_stops_and_drives_on_is_a_whole_build_s_picture_at_every_step() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut world = moving::earth(512.0, 8.0);
    let yard = moving::yard(&mut world, [0.0, 0.0]);
    let ground = world.build_ground().unwrap().unwrap();
    let field = Some(&*ground.field);
    let mut r = WorldRenderer::new_for_stills(device.clone(), queue.clone());
    let mut whole = WorldRenderer::new_for_stills(device, queue);
    for renderer in [&mut r, &mut whole] {
        moving::provide(renderer);
    }
    let camera = near([0.0, 0.0]);
    // Step `i` of the way round the ring: the car, its wheels rolled and steered, its mount
    // trained, on both renderers; the car of `r` synced, the frame posed at the step's time.
    let step = |r: &mut WorldRenderer, whole: &mut WorldRenderer, world: &mut World, i: usize| {
        let (at, yaw) = ring(i);
        moving::drive(world, &yard, at, yaw, 0.0);
        for renderer in [&mut *r, &mut *whole] {
            renderer.set_wheels(moving::wheels(&yard, i as f64 * 20.0, 8.0));
            renderer.set_mounts(moving::mounts(&yard, i as f64));
        }
        assert_eq!(r.sync(world, field), Vec::<String>::new());
        r.advance(camera, i as f64 / 60.0).unwrap();
    };
    let at = |r: &mut WorldRenderer,
              whole: &mut WorldRenderer,
              world: &mut World,
              name: &str,
              i: usize| {
        step(r, whole, world, i);
        same_as_a_whole_build(
            r,
            whole,
            world,
            field,
            camera,
            &format!("parked-wheels-{name}"),
        );
    };
    // It drives.
    for (name, i) in [("drive-10", 10), ("drive-40", 40), ("drive-60", 60)] {
        at(&mut r, &mut whole, &mut world, name, i);
    }
    // It stops: the first frame at rest, and the sixtieth.
    r.advance(camera, 61.0 / 60.0).unwrap();
    same_as_a_whole_build(
        &mut r,
        &mut whole,
        &world,
        field,
        camera,
        "parked-wheels-stop-first",
    );
    for i in 62..=121 {
        r.advance(camera, i as f64 / 60.0).unwrap();
    }
    same_as_a_whole_build(
        &mut r,
        &mut whole,
        &world,
        field,
        camera,
        "parked-wheels-stop-60",
    );
    // And drives on.
    for (name, i) in [("on-first", 61), ("on-10", 70), ("on-60", 120)] {
        at(&mut r, &mut whole, &mut world, name, i);
    }
}

/// A parked vehicle's parts, its wheels and hubs, its ring and its cradle, stand where the
/// simulation last said of them, and are drawn there at once when something else moved: a
/// part that starts to move, the vehicle put elsewhere in its ground cell and in the cell
/// beside, a picture from another eye, frames in which the vehicle is out of the view and
/// back, and with the cells streamed the eye gone to other cells and back. Every picture is
/// a whole build's, to the pixel, and a part is written only where its place changed. The
/// pictures are written to `out/body-models-parked-*.png`.
#[test]
fn a_parked_vehicle_s_parts_are_posed_at_once_whatever_else_moved() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut world = moving::earth(512.0, 8.0);
    // In the middle of a ground cell of the renderer (8 m), where a move of a few metres
    // stays within it.
    let middle = [4.0, -12.0];
    let yard = moving::yard(&mut world, middle);
    world.remove_entity(yard.driver).unwrap();
    let ground = world.build_ground().unwrap().unwrap();
    let field = Some(&*ground.field);
    let mut r = WorldRenderer::new_for_stills(device.clone(), queue.clone());
    let mut whole = WorldRenderer::new_for_stills(device, queue);
    for renderer in [&mut r, &mut whole] {
        moving::provide(renderer);
    }
    let camera = near(middle);
    // `n` frames from `eye` with the world as it is: how many instances they wrote.
    let frames = |r: &mut WorldRenderer, from: usize, n: usize, eye: Camera| -> u64 {
        let before = r.instance_writes();
        for i in 0..n {
            r.advance(eye, (from + i) as f64 / 60.0).unwrap();
        }
        r.instance_writes() - before
    };
    let said = |renderer: &mut WorldRenderer, wheels: f64, mounts: f64| {
        renderer.set_wheels(moving::wheels(&yard, wheels, 12.0));
        renderer.set_mounts(moving::mounts(&yard, mounts));
    };

    // Driven into the middle of its cell: its wheels turned and sprung, its mount trained.
    moving::drive_empty(&mut world, &yard, middle, 90.0, 0.0);
    said(&mut r, 150.0, 80.0);
    said(&mut whole, 150.0, 80.0);
    let posed = same_as_a_whole_build(&mut r, &mut whole, &world, field, camera, "parked-posed");
    let before = held(&r);

    // At rest: nothing is written, frame after frame.
    assert_eq!(
        frames(&mut r, 1, 30, camera),
        0,
        "30 frames at rest write nothing"
    );

    // A part that starts to move: the wheels roll on. Four are written where they are, and
    // the picture is a whole build's.
    said(&mut r, 190.0, 80.0);
    said(&mut whole, 190.0, 80.0);
    let written = r.instance_writes();
    let rolled = same_as_a_whole_build(&mut r, &mut whole, &world, field, camera, "parked-rolled");
    assert_eq!(
        r.instance_writes() - written,
        4,
        "the wheels that roll on are written where they are: the hubs, the ring and the cradle \
         stand"
    );
    assert!(
        differing(&posed, &rolled) > 0,
        "the wheels are drawn rolled on"
    );
    assert_eq!(
        frames(&mut r, 40, 10, camera),
        0,
        "and nothing after, while they stand"
    );

    // The vehicle put elsewhere, its wheels and its mount as they were: within its ground
    // cell, then in the cell beside. Its ten parts are written at once where it stands now,
    // and the picture is a whole build's; nothing is written after, while it stands.
    let beside = [middle[0] + 5.0, middle[1] + 2.0];
    for (name, to, yaw, eye) in [
        (
            "parked-elsewhere",
            [middle[0] + 2.5, middle[1] - 1.0],
            120.0,
            camera,
        ),
        ("parked-other-cell", beside, 60.0, near(beside)),
    ] {
        moving::drive_empty(&mut world, &yard, to, yaw, 0.0);
        let written = r.instance_writes();
        same_as_a_whole_build(&mut r, &mut whole, &world, field, eye, name);
        let parts = r.instance_writes() - written;
        assert!(
            parts >= 10,
            "{name}: the ten parts are written at once, beside the car's own instances: {parts}"
        );
        assert_eq!(
            frames(&mut r, 100, 10, eye),
            0,
            "{name}: and nothing after, while it stands"
        );
    }
    let camera = near(beside);

    // A picture from another eye, with no sync between: the parts stay where they were
    // written, and nothing is written.
    let other = Camera {
        position: [beside[0] - 5.0, 1.5, beside[1] + 5.0],
        target: [beside[0], 1.0, beside[1]],
        fov_y_deg: 50.0,
    };
    let written = r.instance_writes();
    let from_other =
        same_as_a_whole_build(&mut r, &mut whole, &world, field, other, "parked-other-eye");
    assert_eq!(
        r.instance_writes() - written,
        0,
        "a picture from another eye writes nothing"
    );
    assert!(
        differing(&rolled, &from_other) > 400,
        "it is another eye's picture"
    );

    // Out of the view for thirty frames and back: nothing is written meanwhile (the eye
    // stays where it is, turned away from the vehicle, so no decal's lift changes either),
    // and the vehicle comes back with its wheels turned and sprung and its mount trained.
    let away = Camera {
        position: camera.position,
        target: [
            2.0 * camera.position[0] - camera.target[0],
            2.0 * camera.position[1] - camera.target[1],
            2.0 * camera.position[2] - camera.target[2],
        ],
        fov_y_deg: camera.fov_y_deg,
    };
    assert_eq!(
        frames(&mut r, 200, 30, away),
        0,
        "frames in which the vehicle is out of the view write nothing"
    );
    same_as_a_whole_build(
        &mut r,
        &mut whole,
        &world,
        field,
        camera,
        "parked-back-in-view",
    );
    assert_eq!(
        held(&r),
        before,
        "nothing was built or uploaded since it was posed"
    );

    // With the cells streamed: the scene is in parts and the vehicle whole over the view.
    // The eye gone to other cells builds the scene in parts again (its items are new, and
    // its parts are written at once), and back the same: it is drawn posed, to the pixel.
    let settings = StreamingSettings {
        radius_m: 120.0,
        band_m: 0.0,
        cells_per_frame: 4,
        budget_bytes: DEFAULT_BUDGET_BYTES,
        cell_m: 64.0,
        memory_bytes: None,
        frustum_far_m: None,
    };
    for renderer in [&mut r, &mut whole] {
        renderer.set_streaming(settings).unwrap();
        renderer.set_view_point(camera.position);
    }
    let written = r.instance_writes();
    let streamed =
        same_as_a_whole_build(&mut r, &mut whole, &world, field, camera, "parked-streamed");
    assert!(streamed.stats.streaming.on, "the cells are streamed");
    assert!(
        r.instance_writes() - written >= 10,
        "built in parts, its ten parts are written at once: {}",
        r.instance_writes() - written
    );
    assert_eq!(
        frames(&mut r, 300, 10, camera),
        0,
        "and nothing after, while it stands"
    );
    let there = [beside[0] - 200.0, 0.0, beside[1] - 200.0];
    let far = Camera {
        position: there,
        target: [there[0] + 20.0, 1.0, there[2] - 20.0],
        fov_y_deg: 55.0,
    };
    for renderer in [&mut r, &mut whole] {
        renderer.set_view_point(there);
    }
    // Out of the scene with the eye in other cells: its cell is not resident, so nothing of
    // it is written; the scene is built in parts again for the cells round the eye.
    let builds = r.rebuild_count();
    assert_eq!(r.sync(&world, field), Vec::<String>::new());
    r.advance(far, 310.0 / 60.0).unwrap();
    assert!(
        r.rebuild_count() == builds + 1,
        "the eye in other cells: the scene is built in parts again: {} builds",
        r.rebuild_count() - builds
    );
    for renderer in [&mut r, &mut whole] {
        renderer.set_view_point(camera.position);
    }
    // And back into view: its items are new, and its parts are written at once.
    let written = r.instance_writes();
    let back = same_as_a_whole_build(
        &mut r,
        &mut whole,
        &world,
        field,
        camera,
        "parked-streamed-back",
    );
    assert!(
        r.instance_writes() - written >= 10,
        "the eye back: the vehicle is drawn posed at once: {}",
        r.instance_writes() - written
    );
    assert_eq!(
        differing(&streamed, &back),
        0,
        "coming back into view, it is the picture it was"
    );
    assert_eq!(
        frames(&mut r, 400, 10, camera),
        0,
        "and nothing after, while it stands"
    );
}

/// The yard's car without its driver, driven into the middle of a ground cell, with both
/// renderers: what the tests of a play over a posed part start from.
struct Posed {
    world: World,
    yard: Yard,
    field: std::sync::Arc<HeightField>,
    r: WorldRenderer,
    whole: WorldRenderer,
    camera: Camera,
}

fn posed_yard(device: &wgpu::Device, queue: &wgpu::Queue) -> Posed {
    let mut world = moving::earth(512.0, 8.0);
    let middle = [4.0, -12.0];
    let yard = moving::yard(&mut world, middle);
    world.remove_entity(yard.driver).unwrap();
    let ground = world.build_ground().unwrap().unwrap();
    let mut r = WorldRenderer::new_for_stills(device.clone(), queue.clone());
    let mut whole = WorldRenderer::new_for_stills(device.clone(), queue.clone());
    for renderer in [&mut r, &mut whole] {
        moving::provide(renderer);
    }
    moving::drive_empty(&mut world, &yard, middle, 90.0, 0.0);
    Posed {
        world,
        yard,
        field: ground.field,
        r,
        whole,
        camera: near(middle),
    }
}

/// `n` frames from `eye` with the world as it is: how many instances they wrote.
fn written_in(r: &mut WorldRenderer, from: usize, n: usize, eye: Camera) -> u64 {
    let before = r.instance_writes();
    for i in 0..n {
        r.advance(eye, (from + i) as f64 / 60.0).unwrap();
    }
    r.instance_writes() - before
}

/// The cradle's nodes out in the world, for the car.
fn cradle_out(car: gamecraft_world::EntityId) -> BTreeMap<gamecraft_world::EntityId, Vec<String>> {
    BTreeMap::from([(car, vec!["cradle".to_owned()])])
}

/// A part at its rest that a play hides is not drawn again by the posing: of a part at its
/// rest the posing holds nothing, so what another posed over it stays, as before 2026-12-26.
/// In the first round of that change a part at its rest was written at its rest again as soon
/// as any other part was held (here the wheels, turned and sprung), by a pass over the list of
/// what to put back: the cradle, out in the world, was drawn from the second frame on.
#[test]
fn a_part_at_its_rest_that_a_play_hides_is_not_drawn_again() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let Posed {
        world,
        yard,
        field,
        mut r,
        mut whole,
        camera,
    } = posed_yard(&device, &queue);
    let field = Some(&*field);
    // The mount at its rest; the wheels turned and sprung, so their parts are held.
    for renderer in [&mut r, &mut whole] {
        renderer.set_wheels(moving::wheels(&yard, 150.0, 12.0));
        renderer.set_out_nodes(cradle_out(yard.car));
    }
    let hidden = same_as_a_whole_build(&mut r, &mut whole, &world, field, camera, "cradle-out");
    assert_eq!(
        written_in(&mut r, 1, 30, camera),
        0,
        "the cradle at its rest is not written again while the wheels are held"
    );
    let still = picture(&mut r, camera);
    assert_eq!(
        differing(&hidden, &still),
        0,
        "and it is still not drawn after thirty frames"
    );
    // The node in: the cradle is drawn, and the picture is another one.
    for renderer in [&mut r, &mut whole] {
        renderer.set_out_nodes(BTreeMap::new());
    }
    let shown = same_as_a_whole_build(&mut r, &mut whole, &world, field, camera, "cradle-in");
    assert!(
        differing(&hidden, &shown) > 20,
        "the cradle is drawn when its node is in: {}",
        differing(&hidden, &shown)
    );
}

/// A play that poses a mount's part in the very frame the mount's pose is first written (the
/// cradle is out as the mount trains), and lets go after: the part keeps the pose the
/// simulation says. In the first round of 2026-12-26 the next frame's putting back at the rest
/// wrote over the pose the record still held as written, and the cradle stayed at its rest
/// until the mount moved.
#[test]
fn a_part_a_play_poses_as_its_pose_is_first_held_keeps_it_when_the_play_lets_go() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let Posed {
        world,
        yard,
        field,
        mut r,
        mut whole,
        camera,
    } = posed_yard(&device, &queue);
    let field = Some(&*field);
    // The mount trains, and the cradle is out, before the first sync: the first frame is the
    // one that writes the mount's pose.
    for renderer in [&mut r, &mut whole] {
        renderer.set_mounts(moving::mounts(&yard, 80.0));
        renderer.set_out_nodes(cradle_out(yard.car));
    }
    same_as_a_whole_build(
        &mut r,
        &mut whole,
        &world,
        field,
        camera,
        "cradle-out-trained",
    );
    // The play lets go: the cradle is where the simulation has the mount.
    for renderer in [&mut r, &mut whole] {
        renderer.set_out_nodes(BTreeMap::new());
    }
    let let_go = same_as_a_whole_build(&mut r, &mut whole, &world, field, camera, "cradle-let-go");
    // The mount really is trained: not the picture of the mount at its rest.
    whole.set_mounts(BTreeMap::new());
    whole.release_world();
    assert_eq!(whole.sync(&world, field), Vec::<String>::new());
    let at_rest = picture(&mut whole, camera);
    assert!(
        differing(&let_go, &at_rest) > 20,
        "the mount is trained: {}",
        differing(&let_go, &at_rest)
    );
    assert_eq!(
        written_in(&mut r, 20, 10, camera),
        0,
        "and nothing after, while it stands"
    );
}

/// A mount taken away of a vehicle in a running world: the vehicle is of the scene's key, so
/// the scene is built again and the ring and the cradle stand at their rest as a whole build
/// draws them. The document cannot leave a part posed without a build (its wheels and mounts,
/// its model and its vehicle component are all of the key, `DrawnEntity`); what the record
/// holds and no frame places any more it puts back itself (`renderer/part_poses.rs`).
#[test]
fn a_mount_taken_away_in_a_running_world_builds_and_stands_at_its_rest() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let Posed {
        mut world,
        yard,
        field,
        mut r,
        mut whole,
        camera,
    } = posed_yard(&device, &queue);
    let field = Some(&*field);
    for renderer in [&mut r, &mut whole] {
        renderer.set_mounts(moving::mounts(&yard, 80.0));
    }
    let trained = same_as_a_whole_build(&mut r, &mut whole, &world, field, camera, "mount-trained");
    // The gunner's mount is taken away.
    for component in &mut world.entity_mut(yard.car).unwrap().components {
        if let Component::Vehicle(vehicle) = component {
            for seat in &mut vehicle.seats {
                seat.mount = None;
            }
        }
    }
    let builds = r.rebuild_count();
    let taken = same_as_a_whole_build(
        &mut r,
        &mut whole,
        &world,
        field,
        camera,
        "mount-taken-away",
    );
    assert_eq!(
        r.rebuild_count(),
        builds + 1,
        "a vehicle changed is a build"
    );
    assert!(
        differing(&trained, &taken) > 20,
        "the ring and the cradle stand at their rest: {}",
        differing(&trained, &taken)
    );
}
