//! A load of soil is drawn (`docs/design/soil.md`, *A load is drawn*), on a real GPU, as the
//! numbers say. From the documents the dump-body scene and the tool-dig scene leave at the
//! moment their carrier is full (`fixtures/load-drawn/`, made with `gamecraft-cli run` of the
//! scenes' own inputs; the last test shows the steps): the picture with the load differs from
//! the picture of the same world without the load inside the carrier's screen box, by more
//! than a threshold, and nowhere else beyond a handful of pixels (the heap stands on the
//! carrier's own face, so its shadow does too); the pixels it changed heap in the soil's
//! colour, not the carrier's. The heap costs one item, one draw and its triangles, and a
//! carrier without a load costs nothing. With cells streamed a body's is whole over the view.
//! It goes with a body that moves without a build, and is made again with the ground a bucket
//! digs. The stills are `out/load-drawn-*.png`; the tests skip without an adapter and fail
//! instead when `GAMECRAFT_REQUIRE_GPU=1`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_math::{DVec3, Portable, deg_to_rad};
use gamecraft_render::mound::Mound;
use gamecraft_render::{
    Camera, Picture, PictureRequest, StreamingSettings, WorldRenderer, encode_png, headless_gpu,
};
use gamecraft_world::{Amount, Component, Entity, Footprint, HeightField, SoilLoad, World};
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());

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

const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;
/// A pixel differs when a channel moved by this much, of 255.
const DIFFERS: u8 = 8;
/// The heap covers at least this many pixels: its plan is metres wide, seen from metres away.
const INSIDE_LEAST_PX: usize = 150;
/// Pixels allowed to differ outside the carrier's screen box: none but the antialiasing of
/// what the box was grown to hold.
const OUTSIDE_MOST_PX: usize = 24;
/// How far the carrier's screen box is grown, in pixels, around the box of the carrier and
/// of the heap it could hold.
const MARGIN_PX: i64 = 6;
/// A patch of bare, sunlit ground in each still, as (x, y) in pixels of the 640 x 360
/// picture: the sand the heap should be the colour of.
const TRUCK_GROUND: (i64, i64) = (560, 300);
const BUCKET_GROUND: (i64, i64) = (560, 200);
/// How far the heap's colour may sit from the ground's, as shares of red and of blue in the
/// sum of its channels: shading moves a heap's brightness, hardly its hue.
const HUE_WITHIN: f64 = 0.03;
/// What bare sand is in a still: its shares of red and of blue, and how far a patch may sit
/// from that to be bare sand at all.
const SAND_SHARES: (f64, f64) = (0.345, 0.30);

/// The dump-body scene with its truck laden: the bed carries 1.2 m3 of sand after the digger
/// dumped twice (`crates/gamecraft-wasmcheck/src/scenarios.rs`, `dump_body`).
const TRUCK: &str = include_str!("fixtures/load-drawn/dump-body-laden.gamecraft");
/// The tool-dig scene with its bucket full and the arm raised: 0.6 m3 of sand, level, four
/// metres up (`crates/gamecraft-wasmcheck/src/scenarios.rs`, `tool_dig`).
const BUCKET: &str = include_str!("fixtures/load-drawn/tool-dig-bucket-full.gamecraft");

fn truck_camera(world: &World) -> Camera {
    let _ = world;
    // Over the truck's right side, as the dump-body report's picture looked at the bed.
    Camera {
        position: [8.5, 4.0, -12.5],
        target: [0.0, 1.0, -4.5],
        fov_y_deg: 55.0,
    }
}

fn bucket_camera(world: &World) -> Camera {
    // From before the arm, a little above the bucket, looking into its opening.
    let at = DVec3::from_array(carrier(world, "Bucket").position);
    Camera {
        position: (at + DVec3::new(1.9, 1.7, 2.6)).to_array(),
        target: (at + DVec3::new(0.0, 0.3, 0.0)).to_array(),
        fov_y_deg: 50.0,
    }
}

struct Scene {
    text: &'static str,
    carrier: &'static str,
    camera: fn(&World) -> Camera,
}

const TRUCK_SCENE: Scene = Scene {
    text: TRUCK,
    carrier: "TruckBed",
    camera: truck_camera,
};
const BUCKET_SCENE: Scene = Scene {
    text: BUCKET,
    carrier: "Bucket",
    camera: bucket_camera,
};

fn scene(which: &Scene) -> (World, std::sync::Arc<HeightField>) {
    let world = World::from_json(which.text).expect("the fixture is a world");
    let ground = world
        .build_ground()
        .unwrap()
        .expect("the fixture has a terrain")
        .field;
    (world, ground)
}

fn carrier<'a>(world: &'a World, name: &str) -> &'a Entity {
    world
        .entities()
        .find(|e| e.name == name)
        .unwrap_or_else(|| panic!("no entity named {name}"))
}

fn carrier_mut<'a>(world: &'a mut World, name: &str) -> &'a mut Entity {
    let id = carrier(world, name).id;
    world.entity_mut(id).expect("it was just there")
}

fn picture(r: &mut WorldRenderer, camera: &Camera) -> Picture {
    r.render(&PictureRequest {
        width: WIDTH,
        height: HEIGHT,
        camera: *camera,
        time_s: 0.0,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

fn save(name: &str, p: &Picture) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out/load-drawn"),
        |out| std::path::PathBuf::from(out).join("load-drawn"),
    );
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

/// Where `point` lands in a picture from `camera`, in pixels.
fn project(camera: &Camera, point: [f64; 3]) -> (f64, f64) {
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let unit = |v: [f64; 3]| {
        let len = dot(v, v).sqrt();
        v.map(|c| c / len)
    };
    let f = unit(sub(camera.target, camera.position));
    let right = unit(cross(f, [0.0, 1.0, 0.0]));
    let up = cross(right, f);
    let d = sub(point, camera.position);
    let (x, y, z) = (dot(d, right), dot(d, up), dot(d, f));
    let half = deg_to_rad(camera.fov_y_deg / 2.0).ptan();
    let aspect = f64::from(WIDTH) / f64::from(HEIGHT);
    (
        (x / z / (half * aspect) + 1.0) * 0.5 * f64::from(WIDTH),
        (1.0 - y / z / half) * 0.5 * f64::from(HEIGHT),
    )
}

/// The box of the carrier `e` and of the heap it could hold when full, in pixels: every
/// corner of its own box and of the one over its top face as high as the soil heaps, round
/// the middle of its opening ([`Mound::of`] at full), grown by [`MARGIN_PX`].
fn screen_box(world: &World, e: &Entity, camera: &Camera) -> [i64; 4] {
    let shape = e.visible_shape().expect("the carrier is a box");
    let [sx, sy, sz] = e.scale.times(shape.size);
    let load = e.load().expect("the carrier is laden");
    let capacity = e.tool().map_or(1.0, |t| t.capacity_m3());
    let full = Mound::of(
        &SoilLoad::new(capacity, &load.soil, None),
        e.tool(),
        shape,
        e.scale,
        world.soil(&load.soil),
    )
    .expect("a full carrier heaps");
    let high = sy + full.height;
    let own = |x: f64, y: f64, z: f64| {
        let p = e.orientation().quaternion() * DVec3::new(x, y, z) + DVec3::from_array(e.position);
        p.to_array()
    };
    let (mut x0, mut y0, mut x1, mut y1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for x in [-sx / 2.0, sx / 2.0] {
        for z in [-sz / 2.0, sz / 2.0] {
            for y in [0.0, sy, high] {
                let (px, py) = project(camera, own(x, y, z));
                let (px, py) = (px.floor() as i64, py.floor() as i64);
                x0 = x0.min(px);
                y0 = y0.min(py);
                x1 = x1.max(px);
                y1 = y1.max(py);
            }
        }
    }
    [
        (x0 - MARGIN_PX).max(0),
        (y0 - MARGIN_PX).max(0),
        (x1 + MARGIN_PX).min(i64::from(WIDTH) - 1),
        (y1 + MARGIN_PX).min(i64::from(HEIGHT) - 1),
    ]
}

/// The pixels where `laden` differs from `empty`: how many inside the box and outside it,
/// the mean sRGB of those inside in both pictures, the median sRGB of the laden ones (the
/// heap's own colour, whatever lies round its edge), and where the ones outside lie.
struct Changed {
    inside: usize,
    outside: usize,
    laden: [f64; 3],
    empty: [f64; 3],
    median: [f64; 3],
    outside_box: Option<[i64; 4]>,
}

fn changed(laden: &Picture, empty: &Picture, the_box: [i64; 4]) -> Changed {
    let mut c = Changed {
        inside: 0,
        outside: 0,
        laden: [0.0; 3],
        empty: [0.0; 3],
        median: [0.0; 3],
        outside_box: None,
    };
    let mut heaped: Vec<[u8; 3]> = Vec::new();
    for y in 0..i64::from(HEIGHT) {
        for x in 0..i64::from(WIDTH) {
            let i = (y as usize * WIDTH as usize + x as usize) * 4;
            let (a, b) = (&laden.rgba[i..i + 3], &empty.rgba[i..i + 3]);
            let most = (0..3).map(|k| a[k].abs_diff(b[k])).max().unwrap_or(0);
            if most < DIFFERS {
                continue;
            }
            let within = x >= the_box[0] && x <= the_box[2] && y >= the_box[1] && y <= the_box[3];
            if within {
                c.inside += 1;
                heaped.push([a[0], a[1], a[2]]);
                for k in 0..3 {
                    c.laden[k] += f64::from(a[k]);
                    c.empty[k] += f64::from(b[k]);
                }
            } else {
                c.outside += 1;
                c.outside_box = Some(match c.outside_box {
                    Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x), y1.max(y)],
                    None => [x, y, x, y],
                });
            }
        }
    }
    if c.inside > 0 {
        c.laden = c.laden.map(|v| v / c.inside as f64);
        c.empty = c.empty.map(|v| v / c.inside as f64);
        for k in 0..3 {
            let mut channel = heaped.iter().map(|p| p[k]).collect::<Vec<_>>();
            channel.sort_unstable();
            c.median[k] = f64::from(channel[channel.len() / 2]);
        }
    }
    c
}

/// The mean sRGB of the 9 x 9 pixels round `at`.
fn patch(p: &Picture, at: (i64, i64)) -> [f64; 3] {
    let mut sum = [0.0; 3];
    let mut n = 0.0;
    for y in at.1 - 4..=at.1 + 4 {
        for x in at.0 - 4..=at.0 + 4 {
            let i = (y as usize * p.width as usize + x as usize) * 4;
            for k in 0..3 {
                sum[k] += f64::from(p.rgba[i + k]);
            }
            n += 1.0;
        }
    }
    sum.map(|v| v / n)
}

/// A colour's shares of red and of blue in the sum of its channels.
fn shares(rgb: [f64; 3]) -> (f64, f64) {
    let sum = rgb[0] + rgb[1] + rgb[2];
    (rgb[0] / sum, rgb[2] / sum)
}

/// The heap's pixels are the colour of the bare ground `ground` of the same still: the
/// ground's own shares are sand's, and the heap's are within [`HUE_WITHIN`] of them.
fn heaped_in_the_grounds_colour(c: &Changed, ground: [f64; 3], what: &str) {
    let (red, blue) = shares(ground);
    assert!(
        (SAND_SHARES.0 - red).abs() <= 0.04 && (SAND_SHARES.1 - blue).abs() <= 0.04,
        "{what}: the ground patch is no bare sand: {ground:?}"
    );
    let (heap_red, heap_blue) = shares(c.median);
    println!(
        "{what}: the heap's median sRGB is {:?}, shares ({heap_red:.3}, {heap_blue:.3}); the \
         ground's {ground:?}, shares ({red:.3}, {blue:.3})",
        c.median.map(|v| v.round())
    );
    assert!(
        (heap_red - red).abs() <= HUE_WITHIN && (heap_blue - blue).abs() <= HUE_WITHIN,
        "{what}: the heap is not the colour of the ground: {:?} against {ground:?}",
        c.median
    );
}

/// Cells of 16 m within 24 m of the camera: the terrain is not all resident, so the scene is
/// in parts, and the truck's cell is among them.
fn cells_of_16_m() -> StreamingSettings {
    StreamingSettings {
        radius_m: 24.0,
        band_m: 0.0,
        cells_per_frame: 4,
        budget_bytes: gamecraft_project::streaming::DEFAULT_BUDGET_BYTES,
        cell_m: 16.0,
        memory_bytes: None,
        frustum_far_m: None,
    }
}

/// How many pixels of two pictures differ.
fn differing(a: &Picture, b: &Picture) -> usize {
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(a, b)| a[..3] != b[..3])
        .count()
}

fn take_load(world: &mut World, name: &str) {
    carrier_mut(world, name)
        .remove_component("load")
        .expect("the carrier was laden");
}

#[test]
fn the_laden_truck_shows_its_load_and_nothing_else_changes() {
    let Some(gpu) = adapter() else {
        return;
    };
    let (mut world, ground) = scene(&TRUCK_SCENE);
    let e = carrier(&world, TRUCK_SCENE.carrier);
    assert!(
        e.load().is_some_and(|l| (l.volume_m3 - 1.2).abs() < 1e-9),
        "the truck carries what the scene left: {:?}",
        e.load()
    );
    let camera = (TRUCK_SCENE.camera)(&world);
    let the_box = screen_box(&world, e, &camera);
    let mut r = gpu.renderer();
    let problems = r.sync(&world, Some(&ground));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(
        r.loads_drawn(),
        1,
        "one heap: the bed's (the bucket is empty)"
    );
    let laden = picture(&mut r, &camera);
    save("load-drawn-truck-laden.png", &laden);
    take_load(&mut world, TRUCK_SCENE.carrier);
    let problems = r.sync(&world, Some(&ground));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.loads_drawn(), 0);
    let empty = picture(&mut r, &camera);
    save("load-drawn-truck-empty.png", &empty);
    let c = changed(&laden, &empty, the_box);
    println!(
        "truck: box {the_box:?}, {} pixels changed inside, {} outside {:?}; inside the mean \
         sRGB is {:?} laden against {:?} empty",
        c.inside,
        c.outside,
        c.outside_box,
        c.laden.map(|v| v.round()),
        c.empty.map(|v| v.round())
    );
    assert!(
        c.inside >= INSIDE_LEAST_PX,
        "{} pixels inside {:?}: the heap is not drawn",
        c.inside,
        the_box
    );
    assert!(
        c.outside <= OUTSIDE_MOST_PX,
        "{} pixels outside the carrier's box {:?}",
        c.outside,
        c.outside_box
    );
    // The heap is the colour of the sand it is, not of the orange bed under it (which the
    // empty still shows where the heap stands: its mean there is the bed's).
    heaped_in_the_grounds_colour(&c, patch(&laden, TRUCK_GROUND), "truck");
    let (bed_red, _) = shares(c.empty);
    assert!(
        bed_red > shares(c.median).0 + 0.015,
        "the bed's red share is {bed_red}: the heap covered it"
    );
}

#[test]
fn the_full_bucket_shows_its_load_and_nothing_else_changes() {
    let Some(gpu) = adapter() else {
        return;
    };
    let (mut world, ground) = scene(&BUCKET_SCENE);
    let e = carrier(&world, BUCKET_SCENE.carrier);
    assert!(
        e.load().is_some_and(|l| (l.volume_m3 - 0.6).abs() < 1e-9),
        "the bucket carries what the scene left: {:?}",
        e.load()
    );
    let camera = (BUCKET_SCENE.camera)(&world);
    let the_box = screen_box(&world, e, &camera);
    let mut r = gpu.renderer();
    let problems = r.sync(&world, Some(&ground));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.loads_drawn(), 1, "one heap: the bucket's");
    let laden = picture(&mut r, &camera);
    save("load-drawn-bucket-laden.png", &laden);
    take_load(&mut world, BUCKET_SCENE.carrier);
    let problems = r.sync(&world, Some(&ground));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.loads_drawn(), 0);
    let empty = picture(&mut r, &camera);
    save("load-drawn-bucket-empty.png", &empty);
    let c = changed(&laden, &empty, the_box);
    println!(
        "bucket: box {the_box:?}, {} pixels changed inside, {} outside {:?}; inside the mean \
         sRGB is {:?} laden against {:?} empty",
        c.inside,
        c.outside,
        c.outside_box,
        c.laden.map(|v| v.round()),
        c.empty.map(|v| v.round())
    );
    assert!(
        c.inside >= INSIDE_LEAST_PX,
        "{} pixels inside {:?}: the heap is not drawn",
        c.inside,
        the_box
    );
    assert!(
        c.outside <= OUTSIDE_MOST_PX,
        "{} pixels outside the carrier's box {:?}",
        c.outside,
        c.outside_box
    );
    // The heap is the colour of the sand it is, not of the grey bucket under it.
    heaped_in_the_grounds_colour(&c, patch(&laden, BUCKET_GROUND), "bucket");
}

#[test]
fn a_load_costs_an_item_its_triangles_and_a_draw_and_nothing_without() {
    let Some(gpu) = adapter() else {
        return;
    };
    let (mut world, ground) = scene(&TRUCK_SCENE);
    let camera = (TRUCK_SCENE.camera)(&world);
    // Laden, in a renderer of its own; then the same world without the load, in another.
    let mut laden = gpu.renderer();
    let problems = laden.sync(&world, Some(&ground));
    assert!(problems.is_empty(), "{problems:?}");
    picture(&mut laden, &camera);
    let (items, bytes, draws) = (
        laden.item_count(),
        laden.resident_bytes(),
        laden.frame_pass_draws(),
    );
    take_load(&mut world, TRUCK_SCENE.carrier);
    let mut empty = gpu.renderer();
    let problems = empty.sync(&world, Some(&ground));
    assert!(problems.is_empty(), "{problems:?}");
    picture(&mut empty, &camera);
    let (empty_items, empty_bytes, empty_draws) = (
        empty.item_count(),
        empty.resident_bytes(),
        empty.frame_pass_draws(),
    );
    let triangles = laden.scene_triangles_uploaded() - empty.scene_triangles_uploaded();
    let total = |passes: &[(&'static str, u32)]| passes.iter().map(|(_, n)| *n).sum::<u32>();
    let per_pass = |passes: &[(&'static str, u32)]| {
        passes
            .iter()
            .map(|(name, n)| format!("{name} {n}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    println!(
        "the heap costs: {} item, {triangles} triangles, {} bytes, {} draws \
         ({} against {} in the passes; laden: {}; empty: {})",
        items - empty_items,
        bytes - empty_bytes,
        total(&draws) - total(&empty_draws),
        draws.len(),
        empty_draws.len(),
        per_pass(&draws),
        per_pass(&empty_draws)
    );
    assert_eq!(items - empty_items, 1, "one item for the heap");
    assert!(
        (8..=22).contains(&triangles),
        "{triangles} triangles for the heap"
    );
    // One draw more in the forward pass, one in the depth pass, and one a cascade in the
    // shadow pass: in no pass two of its own, in none less than before.
    assert_eq!(draws.len(), empty_draws.len(), "the same passes");
    let of = |passes: &[(&'static str, u32)], name: &str| {
        passes
            .iter()
            .find(|(pass, _)| *pass == name)
            .map(|(_, n)| *n)
    };
    for pass in ["forward", "depth"] {
        assert_eq!(
            of(&draws, pass).unwrap_or(0),
            of(&empty_draws, pass).unwrap_or(0) + 1,
            "one draw more in the {pass} pass: {draws:?} against {empty_draws:?}"
        );
    }
    let cascades = of(&draws, "shadow").unwrap_or(0) - of(&empty_draws, "shadow").unwrap_or(0);
    assert!(
        (1..=4).contains(&cascades),
        "one draw a cascade in the shadow pass: {draws:?} against {empty_draws:?}"
    );
    assert!(
        draws
            .iter()
            .zip(&empty_draws)
            .all(|((_, a), (_, b))| *a >= *b && *a - *b <= 4),
        "{draws:?} against {empty_draws:?}"
    );
    // Out of parts the budget's count is not kept (0): the streamed test counts the heap's
    // bytes.
    assert_eq!((bytes, empty_bytes), (0, 0));
}

#[test]
fn with_cells_streamed_the_heap_is_drawn_over_the_view() {
    let Some(gpu) = adapter() else {
        return;
    };
    let (mut world, ground) = scene(&TRUCK_SCENE);
    let camera = (TRUCK_SCENE.camera)(&world);
    let the_box = screen_box(&world, carrier(&world, TRUCK_SCENE.carrier), &camera);
    let mut r = gpu.renderer();
    r.set_streaming(cells_of_16_m()).unwrap();
    r.set_view_point(camera.position);
    let problems = r.sync(&world, Some(&ground));
    assert!(problems.is_empty(), "{problems:?}");
    let laden = picture(&mut r, &camera);
    assert!(laden.stats.streaming.on, "the cells are streamed");
    assert_eq!(
        r.loads_drawn(),
        1,
        "the bed moves, so its heap is whole over the view"
    );
    save("load-drawn-truck-streamed.png", &laden);
    let bytes = r.resident_bytes();
    take_load(&mut world, TRUCK_SCENE.carrier);
    let problems = r.sync(&world, Some(&ground));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.loads_drawn(), 0);
    let empty = picture(&mut r, &camera);
    assert_eq!(r.resident_bytes(), bytes, "the heap is no cell's");
    let c = changed(&laden, &empty, the_box);
    println!(
        "streamed: {} pixels changed inside {:?}, {} outside {:?}",
        c.inside, the_box, c.outside, c.outside_box
    );
    assert!(c.inside >= INSIDE_LEAST_PX, "{} pixels inside", c.inside);
    assert!(c.outside <= OUTSIDE_MOST_PX, "{} pixels outside", c.outside);
}

/// The truck's bed moves without a build (it is a body's shape), and its heap goes with it:
/// the picture is a fresh build's.
#[test]
fn the_heap_goes_with_a_bed_that_moves() {
    let Some(gpu) = adapter() else {
        return;
    };
    for streamed in [false, true] {
        let (mut world, ground) = scene(&TRUCK_SCENE);
        let camera = (TRUCK_SCENE.camera)(&world);
        let renderer = || {
            let mut r = gpu.renderer();
            if streamed {
                r.set_streaming(cells_of_16_m()).unwrap();
                r.set_view_point(camera.position);
            }
            r
        };
        let mut r = renderer();
        assert_eq!(r.sync(&world, Some(&ground)), Vec::<String>::new());
        let builds = r.rebuild_count();
        let still = picture(&mut r, &camera);
        carrier_mut(&mut world, TRUCK_SCENE.carrier).position[1] += 1.0;
        assert_eq!(r.sync(&world, Some(&ground)), Vec::<String>::new());
        assert_eq!(r.rebuild_count(), builds, "streamed {streamed}: no build");
        let moved = picture(&mut r, &camera);
        assert!(differing(&still, &moved) > INSIDE_LEAST_PX);
        let mut fresh = renderer();
        assert_eq!(fresh.sync(&world, Some(&ground)), Vec::<String>::new());
        assert_eq!(
            differing(&moved, &picture(&mut fresh, &camera)),
            0,
            "streamed {streamed}: the heap is where a whole build has it"
        );
    }
}

/// A bucket fills in the tick its ground goes: the ground is redrawn by its chunks alone, and
/// the heap is made again with it, then goes when the load does.
#[test]
fn the_heap_changes_in_the_sync_that_redraws_the_dug_ground() {
    let Some(gpu) = adapter() else {
        return;
    };
    for streamed in [false, true] {
        let (laden, _) = scene(&TRUCK_SCENE);
        let load = carrier(&laden, TRUCK_SCENE.carrier).load().cloned();
        let mut before = laden;
        take_load(&mut before, TRUCK_SCENE.carrier);
        let mut ground = before.build_ground().unwrap().unwrap();
        let camera = (TRUCK_SCENE.camera)(&before);
        let mut r = gpu.renderer();
        if streamed {
            r.set_streaming(cells_of_16_m()).unwrap();
            r.set_view_point(camera.position);
        }
        assert_eq!(r.sync(&before, Some(&ground.field)), Vec::<String>::new());
        assert_eq!(r.loads_drawn(), 0);
        let (builds, items) = (r.rebuild_count(), r.item_count());
        // Filled, then filled further, then emptied: each with a dig in the same sync.
        let more = load
            .clone()
            .map(|l| SoilLoad::new(2.0 * l.volume_m3, &l.soil, None));
        for (n, now) in [load, more, None].into_iter().enumerate() {
            let mut after = before.clone();
            let firm = ground.firm.clone().unwrap_or_else(|| ground.field.clone());
            let taken = after
                .soil_take(
                    &Footprint::Disc {
                        center: [6.0, -2.0 - n as f64],
                        radius_m: 1.0,
                        falloff: 0.0,
                    },
                    Amount::Depth(0.2),
                    Some(&firm),
                )
                .unwrap();
            assert!(taken.samples > 0, "the dig met the ground");
            ground = after.rebuild_ground(&before, &ground).unwrap().unwrap();
            let heaps = usize::from(now.is_some());
            match now {
                Some(load) => {
                    carrier_mut(&mut after, TRUCK_SCENE.carrier)
                        .set_component(Component::Load(load));
                }
                None => take_load(&mut after, TRUCK_SCENE.carrier),
            }
            assert_eq!(r.sync(&after, Some(&ground.field)), Vec::<String>::new());
            assert_eq!(r.rebuild_count(), builds, "only the ground was redrawn");
            assert_eq!(r.ground_rebuild_count(), n as u64 + 1);
            assert_eq!(r.loads_drawn(), heaps, "streamed {streamed}, sync {n}");
            assert_eq!(r.item_count(), items + heaps, "the old heap is gone");
            before = after;
        }
    }
}
