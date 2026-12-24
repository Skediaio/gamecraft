//! What is whole over the view keeps every look of its entities while cells are streamed
//! (`docs/design/streaming.md`, *In the renderer, as built*), on a real GPU, as the pixels and
//! the counts say. A vehicle drawn by a shape (a box for its body, four wheels, no model) shows
//! its body in a streamed picture as in a whole one: the picture differs from that of the same
//! scene with the body hidden inside the body's screen box by more than a threshold, and the
//! pixels that differ are the body's colour. The body costs one item and its draws, in a
//! streamed scene as in a whole one. With every cell resident the streamed picture is the whole
//! build's, bit for bit, and the streamed scene holds as many items and draws as many draws in
//! each pass: a body drawn by a cell's part and by the view both would be one item more. The
//! body is where the car stands after the view moved to other cells and after the car moved;
//! and a lamp of a character that walks is in the streamed scene with cells left out, is the
//! whole build's bit for bit with every cell resident, and follows the character without a
//! rebuild. A prism that is whole over the view (a post that has
//! a cable) has its walls made again where the ground under them was dug, without building the
//! parts whole, as a cell's prism has: the picture is a whole build of the dug document's.
//!
//! Regression test (2026-12-21): until then what was whole over the view drew cables, wheels,
//! models, characters, sheets, roads and far levels, and never a shape, a decal or a glow, so a
//! shape-drawn vehicle lost its body and a walking character its lamp in every streamed
//! picture. The stills are `out/streamshapes/`; the tests skip without an adapter and fail
//! instead with `GAMECRAFT_REQUIRE_GPU=1`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_project::streaming::{DEFAULT_BUDGET_BYTES, StreamingSettings};
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::{
    Amount, Cable, Character, Component, EntityDraft, EntityId, Footprint, Glow, Ground,
    HeightField, Shape, ShapeKind, Terrain, TerrainSource, World, prism::Base,
};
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
/// The body covers at least this many pixels: two metres wide and four long, seen from nine
/// metres away.
const INSIDE_LEAST_PX: usize = 300;
/// How far the body's screen box is grown, in pixels, to hold the antialiasing of its edges.
const MARGIN_PX: i64 = 4;

/// The car's body: narrow enough that its wheels are seen whole from its side.
const BODY: [f64; 3] = [2.0, 0.8, 4.0];
/// A dark blue, the body's own colour: nothing else in the yard is blue alone.
const BODY_COLOR: [f32; 3] = [0.05, 0.1, 0.6];
/// Where each wheel hangs in the entity's frame: front left, front right, rear left, rear
/// right (the car faces -z).
const WHEEL_XZ: [[f64; 2]; 4] = [[1.25, -1.3], [-1.25, -1.3], [1.25, 1.3], [-1.25, 1.3]];
const WHEEL_RADIUS: f64 = 0.35;
const SUSPENSION: f64 = 0.3;
/// Where the car stands so that its wheels touch the ground: off the terrain's middle lines,
/// which are the borders of its terrain chunks (128 m), so that the cells round the camera
/// touch one chunk of the four and a radius leaves the other three out.
const CAR_AT: [f64; 3] = [48.0, WHEEL_RADIUS + SUSPENSION, 48.0];

/// A place in the yard, by its metres from the car along x and z, on the ground.
fn at(relative: [f64; 2]) -> [f64; 3] {
    [CAR_AT[0] + relative[0], 0.0, CAR_AT[2] + relative[1]]
}

/// Where the camera stands: [`at`], at the height of its eye.
fn eye(relative: [f64; 2]) -> [f64; 3] {
    [CAR_AT[0] + relative[0], 1.6, CAR_AT[2] + relative[1]]
}

/// Cubes of 1.5 m, each of a colour of its own, round the car, by their metres from it. The
/// last two stand beyond 24 m of the camera, so a radius of 24 m leaves them out.
const CUBES: [([f64; 2], [f32; 3]); 8] = [
    ([-10.0, 8.0], [0.8, 0.2, 0.2]),
    ([-4.0, 16.0], [0.2, 0.8, 0.2]),
    ([6.0, 13.0], [0.2, 0.2, 0.8]),
    ([14.0, 4.0], [0.9, 0.8, 0.1]),
    ([-16.0, -6.0], [0.8, 0.2, 0.8]),
    ([20.0, -14.0], [0.1, 0.8, 0.8]),
    ([-40.0, 30.0], [0.5, 0.5, 0.5]),
    ([50.0, -50.0], [0.9, 0.5, 0.1]),
];

/// In front of the car and to its left (its +x side), low: both left wheels seen whole.
const CAMERA: Camera = Camera {
    position: [54.0, 1.6, 41.0],
    target: [48.0, 0.6, 48.0],
    fov_y_deg: 50.0,
};

/// The car's body as a component.
fn body() -> Component {
    Component::Shape(Shape {
        visible: true,
        kind: ShapeKind::Box,
        size: BODY,
        color: BODY_COLOR,
        solid: true,
        ..Shape::default()
    })
}

/// Adds the shape-drawn car (a body, a `vehicle` with four wheels, no model) at `at`, and says
/// its id.
fn car(world: &mut World, at: [f64; 3]) -> EntityId {
    let wheels: Vec<serde_json::Value> = WHEEL_XZ
        .iter()
        .map(|[x, z]| {
            serde_json::json!({
                "position": [*x, 0.0, *z],
                "radius_m": WHEEL_RADIUS,
                "suspension_m": SUSPENSION,
            })
        })
        .collect();
    world
        .add_entity(EntityDraft {
            name: "Car".into(),
            position: at,
            components: vec![
                body(),
                serde_json::from_value(serde_json::json!({"type": "body"})).unwrap(),
                serde_json::from_value(serde_json::json!({"type": "vehicle", "wheels": wheels}))
                    .unwrap(),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

fn cube(world: &mut World, at: [f64; 3], color: [f32; 3]) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "Cube".into(),
            position: at,
            components: vec![Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [1.5; 3],
                color,
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A flat yard of 256 m (128 x 128 cells of 2 m: four terrain chunks) at two in the afternoon,
/// with the shape-drawn car at [`CAR_AT`] and the cubes round it. Says the yard, its height
/// field and the car's id.
fn yard() -> (World, HeightField, EntityId) {
    let mut world = World::new("yard with a car", 5);
    let terrain = Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    };
    let heights = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 14.0;
    let the_car = car(&mut world, CAR_AT);
    for (relative, color) in CUBES {
        cube(&mut world, at(relative), color);
    }
    world.validate().unwrap();
    (world, heights, the_car)
}

/// The streamer's rule: cells of side `cell_m` within `radius_m` of the view, none beyond.
fn settings(radius_m: f64, cell_m: f64) -> StreamingSettings {
    StreamingSettings {
        radius_m,
        band_m: 0.0,
        cells_per_frame: 4,
        budget_bytes: DEFAULT_BUDGET_BYTES,
        cell_m,
        memory_bytes: None,
        frustum_far_m: None,
    }
}

/// Shows or hides the body of the car `the_car`.
fn show_body(world: &mut World, the_car: EntityId, visible: bool) {
    world
        .entity_mut(the_car)
        .unwrap()
        .shape_mut()
        .unwrap()
        .visible = visible;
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
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out/streamshapes"),
        |out| std::path::PathBuf::from(out).join("streamshapes"),
    );
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

/// The body's screen box, in pixels: every corner of the chassis as the car stands at `at`
/// (it is not turned), seen from `camera`, grown by [`MARGIN_PX`].
fn body_box(at: [f64; 3], camera: &Camera) -> [i64; 4] {
    let aspect = f64::from(WIDTH) / f64::from(HEIGHT);
    let (mut x0, mut y0, mut x1, mut y1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for x in [-BODY[0] / 2.0, BODY[0] / 2.0] {
        for z in [-BODY[2] / 2.0, BODY[2] / 2.0] {
            for y in [0.0, BODY[1]] {
                let [px, py] = camera
                    .project([at[0] + x, at[1] + y, at[2] + z], aspect)
                    .expect("a corner of the body is in front of the camera");
                let (px, py) = (
                    ((px * 0.5 + 0.5) * f64::from(WIDTH)).floor() as i64,
                    ((0.5 - py * 0.5) * f64::from(HEIGHT)).floor() as i64,
                );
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

/// The pixels where a picture with the body differs from one without: how many inside the
/// body's box and outside it, and the median sRGB of the body's own pixels (those inside that
/// differ), whatever lies round its edge.
struct Changed {
    inside: usize,
    outside: usize,
    median: [f64; 3],
}

fn changed(with: &Picture, without: &Picture, the_box: [i64; 4]) -> Changed {
    let mut c = Changed {
        inside: 0,
        outside: 0,
        median: [0.0; 3],
    };
    let mut shown: Vec<[u8; 3]> = Vec::new();
    for y in 0..i64::from(HEIGHT) {
        for x in 0..i64::from(WIDTH) {
            let i = (y as usize * WIDTH as usize + x as usize) * 4;
            let (a, b) = (&with.rgba[i..i + 3], &without.rgba[i..i + 3]);
            if (0..3).map(|k| a[k].abs_diff(b[k])).max().unwrap_or(0) < DIFFERS {
                continue;
            }
            if x >= the_box[0] && x <= the_box[2] && y >= the_box[1] && y <= the_box[3] {
                c.inside += 1;
                shown.push([a[0], a[1], a[2]]);
            } else {
                c.outside += 1;
            }
        }
    }
    for k in 0..3 {
        let mut channel = shown.iter().map(|p| p[k]).collect::<Vec<_>>();
        channel.sort_unstable();
        c.median[k] = channel
            .get(channel.len() / 2)
            .map_or(0.0, |v| f64::from(*v));
    }
    c
}

/// How the body shows from `camera` where the car stands: the picture of the scene as the world
/// is against the picture of the same scene with the body hidden, and what the body costs: the
/// items the scene holds and the draws of each pass with it and without it. The world and the
/// scene are left as they were.
struct Shown {
    changed: Changed,
    items: usize,
    draws: Vec<(&'static str, u32)>,
    items_without: usize,
    draws_without: Vec<(&'static str, u32)>,
}

fn body_shown(
    r: &mut WorldRenderer,
    world: &mut World,
    ground: &HeightField,
    the_car: EntityId,
    at: [f64; 3],
    camera: &Camera,
    still: &str,
) -> Shown {
    let the_box = body_box(at, camera);
    let problems = r.sync(world, Some(ground));
    assert!(problems.is_empty(), "{still}: {problems:?}");
    let with = picture(r, camera);
    assert!(with.problems.is_empty(), "{still}: {:?}", with.problems);
    save(still, &with);
    let (items, draws) = (r.item_count(), r.frame_pass_draws());
    show_body(world, the_car, false);
    let problems = r.sync(world, Some(ground));
    assert!(
        problems.is_empty(),
        "{still}, the body hidden: {problems:?}"
    );
    let without = picture(r, camera);
    assert!(
        without.problems.is_empty(),
        "{still}, the body hidden: {:?}",
        without.problems
    );
    let (items_without, draws_without) = (r.item_count(), r.frame_pass_draws());
    show_body(world, the_car, true);
    let problems = r.sync(world, Some(ground));
    assert!(problems.is_empty(), "{still}, the body back: {problems:?}");
    Shown {
        changed: changed(&with, &without, the_box),
        items,
        draws,
        items_without,
        draws_without,
    }
}

/// The draws of each pass as one line, for the output.
fn per_pass(draws: &[(&'static str, u32)]) -> String {
    draws
        .iter()
        .map(|(name, n)| format!("{name} {n}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn draws_of(draws: &[(&'static str, u32)], pass: &str) -> u32 {
    draws
        .iter()
        .find(|(name, _)| *name == pass)
        .map_or(0, |(_, n)| *n)
}

/// What a shown body is asked for: its pixels inside its box, and of the body's colour; and
/// its cost: one item (drawn by one build: twice would be two), a shadow in one cascade at
/// the least, and in no pass fewer draws than without it. An item more is not a draw more in
/// the forward and the depth pass: what stands is drawn in one multi-draw a pass.
fn the_body_is_drawn_once(shown: &Shown, what: &str) {
    let c = &shown.changed;
    println!(
        "{what}: {} pixels changed inside the body's box, {} outside; the body's median sRGB \
         is {:?}; the body costs {} item and the draws go from ({}) to ({})",
        c.inside,
        c.outside,
        c.median.map(|v| v.round()),
        shown.items.saturating_sub(shown.items_without),
        per_pass(&shown.draws_without),
        per_pass(&shown.draws),
    );
    assert!(
        c.inside >= INSIDE_LEAST_PX,
        "{what}: {} pixels inside the body's box: the body is not drawn",
        c.inside
    );
    let [red, green, blue] = c.median;
    assert!(
        blue > red.max(green),
        "{what}: the pixels inside the body's box are not the body's blue: {:?}",
        c.median
    );
    assert_eq!(
        shown.items,
        shown.items_without + 1,
        "{what}: one item for the body, drawn once"
    );
    assert_eq!(shown.draws.len(), shown.draws_without.len());
    for (pass, a) in &shown.draws {
        let b = draws_of(&shown.draws_without, pass);
        assert!(
            *a >= b,
            "{what}: fewer draws in the {pass} pass with the body than without: ({}) against              ({})",
            per_pass(&shown.draws),
            per_pass(&shown.draws_without)
        );
    }
    let shadow = draws_of(&shown.draws, "shadow") - draws_of(&shown.draws_without, "shadow");
    assert!(
        (1..=4).contains(&shadow),
        "{what}: the body casts a shadow in one cascade at the least: ({}) against ({})",
        per_pass(&shown.draws),
        per_pass(&shown.draws_without)
    );
    assert!(
        shown
            .draws
            .iter()
            .zip(&shown.draws_without)
            .all(|((_, a), (_, b))| *a >= *b && *a - *b <= 4),
        "{what}: ({}) against ({})",
        per_pass(&shown.draws),
        per_pass(&shown.draws_without)
    );
}

/// A shape-drawn vehicle keeps its body while cells are streamed: with cells of 16 m within
/// 24 m of the camera (the far cubes and three of the four terrain chunks are beyond), the
/// body's pixels are in the streamed picture, in the body's colour, and the body costs what it
/// costs in a whole build: one item.
#[test]
fn a_shape_drawn_vehicle_keeps_its_body_while_cells_stream() {
    let Some(gpu) = adapter() else {
        return;
    };
    let (mut world, ground, the_car) = yard();
    // The same scene from one build, for the cost and the still.
    let mut whole = gpu.renderer();
    let shown = body_shown(
        &mut whole,
        &mut world,
        &ground,
        the_car,
        CAR_AT,
        &CAMERA,
        "streamshapes-whole.png",
    );
    the_body_is_drawn_once(&shown, "whole");

    let mut streamed = gpu.renderer();
    streamed.set_streaming(settings(24.0, 16.0)).unwrap();
    streamed.set_view_point(CAMERA.position);
    let problems = streamed.sync(&world, Some(&ground));
    assert!(problems.is_empty(), "{problems:?}");
    let first = picture(&mut streamed, &CAMERA);
    assert!(first.problems.is_empty(), "{:?}", first.problems);
    let stats = first.stats.streaming;
    assert!(stats.on, "the cells are streamed");
    assert!(
        stats.chunks_left_out > 0 && stats.entities_left_out > 0,
        "the scene is in parts: {stats:?}"
    );
    let shown = body_shown(
        &mut streamed,
        &mut world,
        &ground,
        the_car,
        CAR_AT,
        &CAMERA,
        "streamshapes-streamed.png",
    );
    the_body_is_drawn_once(&shown, "streamed");
}

/// With every cell resident a streamed scene is the whole one, item for item: the picture is
/// the same bit for bit, the scene holds as many items, draws as many draws in each pass, and
/// shows the lamp of the walking character. An entity drawn by a cell's part and by the view
/// both would be one item more; one whole over the view that a cell's part never drew, as the
/// body and the lamp were, one less.
#[test]
fn with_every_cell_resident_the_streamed_scene_is_the_whole_one_item_for_item() {
    let Some(gpu) = adapter() else {
        return;
    };
    let (mut world, ground, _the_car) = yard();
    // A character that walks, with a lamp: whole over the view as the car is.
    world
        .add_entity(EntityDraft {
            name: "Walker".into(),
            position: at([4.0, 7.0]),
            components: vec![
                Component::Character(Character::default()),
                Component::Glow(Glow::new([1.2, 1.0], [1.0, 0.1, 0.1], 20.0).two_sided()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();

    let mut whole = gpu.renderer();
    let problems = whole.sync(&world, Some(&ground));
    assert!(problems.is_empty(), "{problems:?}");
    let whole_picture = picture(&mut whole, &CAMERA);
    assert!(
        whole_picture.problems.is_empty(),
        "{:?}",
        whole_picture.problems
    );
    save("streamshapes-whole.png", &whole_picture);
    let (whole_items, whole_draws, whole_glows) = (
        whole.item_count(),
        whole.frame_pass_draws(),
        whole.glow_instances(),
    );
    assert_eq!(whole_glows, 1, "the whole scene shows the lamp");

    // Cells of 64 m within 300 m: the yard is 256 m, so every cell of it is resident.
    let mut streamed = gpu.renderer();
    streamed.set_streaming(settings(300.0, 64.0)).unwrap();
    streamed.set_view_point(CAMERA.position);
    let problems = streamed.sync(&world, Some(&ground));
    assert!(problems.is_empty(), "{problems:?}");
    let streamed_picture = picture(&mut streamed, &CAMERA);
    assert!(
        streamed_picture.problems.is_empty(),
        "{:?}",
        streamed_picture.problems
    );
    save("streamshapes-all-resident.png", &streamed_picture);
    let stats = streamed_picture.stats.streaming;
    assert!(
        stats.on && stats.entities_left_out == 0 && stats.chunks_left_out == 0,
        "every cell is resident: {stats:?}"
    );
    assert_eq!(
        streamed_picture.rgba, whole_picture.rgba,
        "the same picture, bit for bit"
    );
    assert_eq!(streamed.glow_instances(), whole_glows, "the lamp");
    let streamed_draws = streamed.frame_pass_draws();
    println!(
        "every cell resident: {} items against {whole_items}; the draws ({}) against ({})",
        streamed.item_count(),
        per_pass(&streamed_draws),
        per_pass(&whole_draws)
    );
    assert_eq!(
        streamed.item_count(),
        whole_items,
        "as many items as the whole scene: one per entity that draws, never two"
    );
    assert_eq!(streamed_draws.len(), whole_draws.len(), "the same passes");
    for ((pass, a), (_, b)) in streamed_draws.iter().zip(&whole_draws) {
        assert_eq!(a, b, "as many draws in the {pass} pass");
    }
}

/// The body is where the car stands after the view moved to other cells (a change of the
/// cells: the parts are not built whole) and after the car moved.
#[test]
fn the_body_is_where_the_car_stands_after_the_view_and_the_car_moved() {
    let Some(gpu) = adapter() else {
        return;
    };
    let (mut world, ground, the_car) = yard();
    let mut streamed = gpu.renderer();
    streamed.set_streaming(settings(24.0, 16.0)).unwrap();
    streamed.set_view_point(CAMERA.position);
    let shown = body_shown(
        &mut streamed,
        &mut world,
        &ground,
        the_car,
        CAR_AT,
        &CAMERA,
        "streamshapes-streamed.png",
    );
    the_body_is_drawn_once(&shown, "streamed, where the view starts");

    // The view moves 17 m east: the cells round it are others, and the car's is among them.
    let moved_view: Camera = Camera {
        position: eye([23.0, -7.0]),
        target: CAR_AT,
        fov_y_deg: 50.0,
    };
    streamed.set_view_point(moved_view.position);
    let problems = streamed.sync(&world, Some(&ground));
    assert!(problems.is_empty(), "{problems:?}");
    let cost = streamed
        .streaming()
        .and_then(|report| report.last_change)
        .expect("a change of the cells");
    println!(
        "the view moved: {} cells came in, {} left, {} bytes uploaded for them, {} for the view",
        cost.cells_added, cost.cells_dropped, cost.cells_bytes, cost.scene_bytes
    );
    assert!(
        cost.cells_dropped > 0 && cost.cells_added > 0,
        "the cells changed and the parts were not built whole: {cost:?}"
    );
    the_body_is_drawn_once(&shown, "streamed, after the view moved");

    // The car drives 5 m east and 3 m north: within the radius of the view, in another cell.
    let car_at = [CAR_AT[0] + 5.0, CAR_AT[1], CAR_AT[2] + 3.0];
    world.entity_mut(the_car).unwrap().position = car_at;
    let close: Camera = Camera {
        position: eye([11.0, -4.0]),
        target: [car_at[0], 0.6, car_at[2]],
        fov_y_deg: 50.0,
    };
    streamed.set_view_point(close.position);
    let shown = body_shown(
        &mut streamed,
        &mut world,
        &ground,
        the_car,
        car_at,
        &close,
        "streamshapes-car-moved.png",
    );
    the_body_is_drawn_once(&shown, "streamed, after the car moved");
}

/// Where two pictures differ by more than `threshold` in a channel: the box of the pixels
/// `[x0, y0, x1, y1]` (inclusive) and how many there are, by how much at most; `None` when none
/// do.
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

/// A pixel of a picture, `[r, g, b, a]`, or black outside it.
fn pixel(p: &Picture, x: i64, y: i64) -> [u8; 4] {
    let i = ((y * i64::from(p.width) + x) * 4) as usize;
    p.rgba
        .get(i..i + 4)
        .map_or([0; 4], |px| px.try_into().unwrap())
}

/// What the test asks of two pictures of one scene from two renderers: the same, bit for bit.
/// Before the assertion it says where they differ, and the corners' pixels.
fn assert_same(a: &Picture, b: &Picture, what: &str) {
    if a.rgba != b.rgba {
        let corners = [(0, 0), (639, 0), (0, 359), (639, 359), (320, 180)];
        println!(
            "{what}: {:?} pixels differ by more than 2 levels; by more than 16: {:?}; the \
             corners and the middle (streamed, whole): {:?}",
            difference(a, b, 2),
            difference(a, b, 16),
            corners
                .iter()
                .map(|(x, y)| (pixel(a, *x, *y), pixel(b, *x, *y)))
                .collect::<Vec<_>>()
        );
    }
    assert_eq!(a.rgba, b.rgba, "{what}");
}

/// A lamp of a character that walks is drawn in a streamed scene, as in a whole one, and
/// follows the character without a rebuild. With cells left out (16 m within 24 m: three of
/// the four terrain chunks and the far cubes are beyond) the lamp is in the scene; with every
/// cell resident (64 m within 300 m) the picture is a whole build's, bit for bit, and is so
/// again after the character walked, which builds nothing.
#[test]
fn a_lamp_of_a_walking_character_is_drawn_while_cells_stream_and_follows_it() {
    let Some(gpu) = adapter() else {
        return;
    };
    let (mut world, ground, _the_car) = yard();
    // A red lamp two-sided, wider than the character, at its feet, seen from above and the
    // south.
    let walker = world
        .add_entity(EntityDraft {
            name: "Walker".into(),
            position: at([-6.0, 9.0]),
            components: vec![
                Component::Character(Character::default()),
                Component::Glow(Glow::new([1.2, 1.0], [1.0, 0.1, 0.1], 20.0).two_sided()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let camera = Camera {
        position: [at([-6.0, 19.0])[0], 6.0, at([-6.0, 19.0])[2]],
        target: at([-6.0, 9.0]),
        fov_y_deg: 50.0,
    };
    let mut streamed = gpu.renderer();
    let mut whole = gpu.renderer();

    // Cells left out: the scene is in parts, and the lamp is in it.
    streamed.set_streaming(settings(24.0, 16.0)).unwrap();
    streamed.set_view_point(camera.position);
    let problems = streamed.sync(&world, Some(&ground));
    assert!(problems.is_empty(), "{problems:?}");
    let far = picture(&mut streamed, &camera);
    assert!(
        far.stats.streaming.on
            && far.stats.streaming.chunks_left_out > 0
            && far.stats.streaming.entities_left_out > 0,
        "cells are left out: {:?}",
        far.stats.streaming
    );
    assert_eq!(streamed.glow_instances(), 1, "the lamp is in the scene");
    save("streamshapes-walker.png", &far);

    // Every cell resident: the same picture as a whole build's, bit for bit.
    streamed.set_streaming(settings(300.0, 64.0)).unwrap();
    streamed.set_view_point(camera.position);
    let problems = streamed.sync(&world, Some(&ground));
    assert!(problems.is_empty(), "{problems:?}");
    let first = picture(&mut streamed, &camera);
    assert_eq!(
        (
            first.stats.streaming.entities_left_out,
            first.stats.streaming.chunks_left_out
        ),
        (0, 0),
        "every cell is resident"
    );
    assert_eq!(streamed.glow_instances(), 1, "the lamp is in the scene");
    let problems = whole.sync(&world, Some(&ground));
    assert!(problems.is_empty(), "{problems:?}");
    let whole_first = picture(&mut whole, &camera);
    assert_eq!(whole.glow_instances(), 1, "the whole scene shows the lamp");
    save("streamshapes-walker-whole.png", &whole_first);
    assert_same(&first, &whole_first, "the lamp as a whole build draws it");

    // Three metres to the east: within the view and within its cell; nothing is built.
    let builds = streamed.rebuild_count();
    world.entity_mut(walker).unwrap().position = at([-3.0, 9.0]);
    let problems = streamed.sync(&world, Some(&ground));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(
        streamed.rebuild_count(),
        builds,
        "a character's walk rebuilds nothing"
    );
    let after = picture(&mut streamed, &camera);
    assert_eq!(streamed.glow_instances(), 1);
    let problems = whole.sync(&world, Some(&ground));
    assert!(problems.is_empty(), "{problems:?}");
    let whole_after = picture(&mut whole, &camera);
    assert_same(&after, &whole_after, "the lamp followed the character");
    save("streamshapes-walker-moved.png", &after);

    // The lamp is what differs where the character stands now: the same scene without it.
    let mut bare = world.clone();
    bare.entity_mut(walker)
        .unwrap()
        .remove_component("glow")
        .unwrap();
    let problems = streamed.sync(&bare, Some(&ground));
    assert!(problems.is_empty(), "{problems:?}");
    let without = picture(&mut streamed, &camera);
    let stands = at([-3.0, 9.0]);
    let aspect = f64::from(WIDTH) / f64::from(HEIGHT);
    let [x, y] = camera.project(stands, aspect).unwrap();
    let (x, y) = (
        ((x * 0.5 + 0.5) * f64::from(WIDTH)) as i64,
        ((0.5 - y * 0.5) * f64::from(HEIGHT)) as i64,
    );
    let w = i64::from(WIDTH);
    let differs = |p: &Picture, q: &Picture, px: i64, py: i64| {
        let i = ((py * w + px) * 4) as usize;
        p.rgba
            .get(i..i + 4)
            .zip(q.rgba.get(i..i + 4))
            .is_some_and(|(a, b)| (0..4).any(|k| a[k].abs_diff(b[k]) > 40))
    };
    let round = |p: &Picture, q: &Picture, half: i64| {
        (-half..=half)
            .flat_map(|dy| (-half..=half).map(move |dx| (x + dx, y + dy)))
            .filter(|(px, py)| differs(p, q, *px, *py))
            .count()
    };
    let bare_moved = round(&after, &without, 40);
    println!("{bare_moved} pixels round where the character stands now differ without the lamp");
    assert!(
        bare_moved >= 20,
        "{bare_moved} pixels: the lamp is not where the character stands now"
    );
}

/// The triangles of one terrain chunk of the yard: 64 by 64 cells of 2 m.
const CHUNK_TRIANGLES: u64 = 64 * 64 * 2;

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

/// How many triangles the walls and the roof of the prism of entity `id` hold over `ground`.
fn prism_triangles(world: &World, id: EntityId, ground: &Ground) -> u64 {
    let e = world.entity(id).unwrap();
    e.visible_shape()
        .unwrap()
        .surface(e, Some(&ground.field), false)
        .unwrap()
        .triangle_count() as u64
}

/// How many pixels of two pictures differ by more than `threshold` in a channel.
fn changed_pixels(a: &Picture, b: &Picture, threshold: u8) -> usize {
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(pa, pb)| (0..3).any(|k| pa[k].abs_diff(pb[k]) > threshold))
        .count()
}

/// A prism that is whole over the view: a post with walls down to the ground (`shape.base`
/// `terrain`) that has a cable to another post. A bite beside it cuts the sample under its
/// west wall: the chunk over the bite is replaced where it stands, the post's item is made
/// again over the dug ground, as a cell's prism would be, and the parts are not built whole.
/// The picture is a whole build of the parts' for the dug document, pixel for pixel.
#[test]
fn a_prism_whole_over_the_view_is_made_again_where_the_ground_under_it_was_dug() {
    let Some(gpu) = adapter() else {
        return;
    };
    let (mut world, _heights, _the_car) = yard();
    let prism = |at: [f64; 3], cable_to: Option<EntityId>| -> EntityDraft {
        let mut components = vec![Component::Shape(Shape {
            visible: true,
            kind: ShapeKind::Prism,
            outline: vec![[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]],
            height_m: Some(3.0),
            base: Base::Terrain,
            color: [0.8, 0.78, 0.7],
            ..Shape::default()
        })];
        if let Some(to) = cable_to {
            components.push(Component::Cable(Cable {
                from_entity: None,
                from: [0.0, 3.0, 0.0],
                to_entity: Some(to),
                to: [0.0, 3.0, 0.0],
                sag_m: 0.5,
                radius_m: 0.04,
                color: [0.05, 0.05, 0.05],
            }));
        }
        EntityDraft {
            name: "Post".into(),
            position: at,
            components,
            ..EntityDraft::default()
        }
    };
    // The far post first: the near one's cable ends at it.
    let far = world.add_entity(prism([42.0, 0.0, 54.0], None)).unwrap();
    let post = world
        .add_entity(prism([42.0, 0.0, 34.0], Some(far)))
        .unwrap();
    let ground0 = world.build_ground().unwrap().unwrap();
    assert_eq!(ground0.field.height_at(40.0, 34.0), Some(0.0));

    // Cells of 16 m within 60 m: both posts' cells are resident, the far cubes' are not.
    let camera = Camera {
        position: [28.0, 9.0, 20.0],
        target: [42.0, 1.0, 36.0],
        fov_y_deg: 60.0,
    };
    let mut r = gpu.renderer();
    r.set_streaming(settings(60.0, 16.0)).unwrap();
    r.set_view_point(camera.position);
    let problems = r.sync(&world, Some(&ground0.field));
    assert!(problems.is_empty(), "{problems:?}");
    let before = picture(&mut r, &camera);
    assert!(
        before.stats.streaming.on && before.stats.streaming.entities_left_out > 0,
        "the scene is in parts: {:?}",
        before.stats.streaming
    );
    save("streamshapes-post-before.png", &before);
    let (chunks, triangles, builds) = (
        r.terrain_chunk_uploads(),
        r.scene_triangles_uploaded(),
        r.rebuild_count(),
    );

    // A bite 2 m west of the post's west wall, two metres deep: the sample under the wall is
    // cut, so the wall's foot goes down with it.
    let (after, ground1) = dig(world.clone(), &world, &ground0, [38.0, 34.0], 2.0, 2.0);
    assert_eq!(ground1.field.height_at(40.0, 34.0), Some(-2.0));
    let post_after = prism_triangles(&after, post, &ground1);
    assert!(post_after > 0);
    let problems = r.sync(&after, Some(&ground1.field));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.ground_rebuild_count(), 1, "the dig was a partial rebuild");
    assert_eq!(r.rebuild_count(), builds, "the parts were not built whole");
    let replaced = r.terrain_chunk_uploads() - chunks;
    let uploaded = r.scene_triangles_uploaded() - triangles;
    println!(
        "a bite beside a post that is whole over the view, cells streamed: {replaced} terrain \
         chunks replaced, {uploaded} triangles (the chunk's {CHUNK_TRIANGLES} and the post's \
         {post_after})"
    );
    assert_eq!(replaced, 1, "the chunk over the bite, and no other");
    assert_eq!(
        uploaded,
        CHUNK_TRIANGLES + post_after,
        "the chunk, and the post's item made again: the far post's and nothing else"
    );
    let dug = picture(&mut r, &camera);
    assert!(dug.problems.is_empty(), "{:?}", dug.problems);
    save("streamshapes-post-dug.png", &dug);
    let moved = changed_pixels(&before, &dug, 16);
    println!("{moved} pixels changed by more than 16 levels");
    assert!(moved > 500, "the pit is not in the picture");

    // A renderer of its own, streaming, building the parts whole for the dug document: the
    // same picture, pixel for pixel.
    let mut whole = gpu.renderer();
    whole.set_streaming(settings(60.0, 16.0)).unwrap();
    whole.set_view_point(camera.position);
    let problems = whole.sync(&after, Some(&ground1.field));
    assert!(problems.is_empty(), "{problems:?}");
    let reference = picture(&mut whole, &camera);
    save("streamshapes-post-whole.png", &reference);
    let seams = changed_pixels(&dug, &reference, 2);
    assert_eq!(
        seams, 0,
        "{seams} pixels differ from a whole build of the parts: the post's walls stayed in \
         the ground before"
    );
}
