//! What a map costs a window's frames, counted (`docs/design/map.md`, *What a frame costs*):
//! a sheet is uploaded in portions while the map is drawn without it, a feature becomes quads
//! once for a zoom, what is outside the picture is not in the frame, and a map that stands
//! still builds nothing. And that nothing of it can be seen: a map panned to a place is, byte
//! for byte, the map opened there. The GPU tests skip without an adapter (and fail with
//! `GAMECRAFT_REQUIRE_GPU=1`). They write `out/render-map-open-*.png` for a person to look at.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_project::MapSheet;
use gamecraft_render::{
    Camera, MapFrame, MapView, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu,
};
use gamecraft_world::World;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Instant;

const W: u32 = 640;
const H: u32 = 360;
const SHEET: &str = "maps/city.png";
const FONT: &str = "ui/font.png";
const SYMBOL: &str = "ui/symbol.png";
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// The most bytes of a sheet one frame may upload.
const MAX_FRAME_BYTES: u64 = 8 * 1024 * 1024;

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

/// A raster `side` pixels wide and tall: paper with a pattern no two places share.
fn raster(side: u32) -> Vec<u8> {
    let mut px = Vec::with_capacity((side * side * 4) as usize);
    for v in 0..side {
        for u in 0..side {
            let line = u % 64 == 0 || v % 64 == 0;
            px.extend([
                if line { 120 } else { 200 + (u % 23) as u8 },
                if line { 130 } else { 190 + (v % 29) as u8 },
                (((u / 5) ^ (v / 7)) % 90) as u8 + 100,
                255,
            ]);
        }
    }
    encode_png(&px, side, side).unwrap()
}

/// Two letters of 5 x 8, an odd width, so that a label's place between two pixels matters.
fn font_png() -> Vec<u8> {
    let mut px = Vec::new();
    for y in 0..8u32 {
        for x in 0..10u32 {
            let (cell, x) = (x / 5, x % 5);
            let ink = x < 4 && y < 7 && (x == 0 || y == 3 || (cell == 1 && (y == 0 || y == 6)));
            px.extend(if ink { [255; 4] } else { [0; 4] });
        }
    }
    encode_png(&px, 10, 8).unwrap()
}

fn symbol_png() -> Vec<u8> {
    let px: Vec<u8> = (0..16 * 16)
        .flat_map(|i| {
            let (x, y) = (i % 16, i / 16);
            [200, 30, 30, if x > y { 255 } else { 60 }]
        })
        .collect();
    encode_png(&px, 16, 16).unwrap()
}

/// The features of a town of `side` metres: turned houses with outlines, roads, a dashed
/// path, names with halos, and symbols.
fn town(side: f64, blocks: u32) -> Vec<Value> {
    let mut features = Vec::new();
    let step = side / f64::from(blocks);
    for i in 0..blocks {
        let at = (f64::from(i) + 0.5) * step;
        features.push(
            json!({"kind": "line", "layer": -1, "width_m": 5, "caps": "round",
            "color": [0.7, 0.62, 0.5, 1],
            "points": [[0, at], [side * 0.4, at + 3.0], [side, at - 4.0]]}),
        );
        features.push(json!({"kind": "line", "width_px": 1.5, "dash_m": 9,
            "color": [0.3, 0.3, 0.45, 0.8], "points": [[at, 0], [at + 6.0, side]]}));
        for j in 0..blocks {
            let (x, z) = (f64::from(i) * step + 4.0, f64::from(j) * step + 4.0);
            let turn = f64::from((i * 7 + j * 3) % 5);
            features.push(json!({"kind": "area",
                "outer": [[x, z], [x + 12.0, z + turn], [x + 12.0 - turn, z + 9.0 + turn],
                    [x - turn, z + 9.0]],
                "fill": [0.75, 0.6, 0.42, 1],
                "outline": {"color": [0.1, 0.07, 0.05, 1], "width_px": 1}}));
            if (i + j) % 4 == 0 {
                features.push(json!({"kind": "label", "at": [x, z], "text": "ABA",
                    "size_px": 8, "color": [0.05, 0.05, 0.05, 1],
                    "halo": {"color": [1, 1, 1, 0.8], "width_px": 1}}));
            }
            if (i + j) % 5 == 0 {
                features.push(
                    json!({"kind": "point", "at": [x + 15.0, z], "image": SYMBOL,
                    "size_px": 11}),
                );
            }
        }
    }
    features
}

/// A sheet of `side` metres at a pixel a metre with `features` over it.
fn sheet(side: u32, features: Vec<Value>) -> Arc<MapSheet> {
    let mut data = json!({
        "name": "city", "image": SHEET,
        "world_to_image": {"a": [0, 0], "a_px": [0, 0], "b": [side, 0], "b_px": [side, 0]},
        "grid": {"origin_m": [0, 0], "square_m": 100, "figures": 6},
        "font": {"image": FONT, "chars": "AB"}
    });
    if !features.is_empty() {
        data["vector"] = json!({"extent_m": [[0, 0], [side, side]], "features": features});
    }
    Arc::new(serde_json::from_value(data).unwrap())
}

fn camera() -> Camera {
    Camera {
        position: [0.0, 2.0, 0.0],
        target: [0.0, 2.0, -1.0],
        fov_y_deg: 70.0,
    }
}

fn renderer(device: &wgpu::Device, queue: &wgpu::Queue, side: u32) -> WorldRenderer {
    let mut r = WorldRenderer::new_for_stills(device.clone(), queue.clone());
    let _ = r.sync(&World::new("sheet", 1), None);
    r.resize(W, H);
    if side > 0 {
        r.provide_asset(SHEET, raster(side));
    }
    r.provide_asset(FONT, font_png());
    r.provide_asset(SYMBOL, symbol_png());
    r
}

fn still(r: &mut WorldRenderer) -> Picture {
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

/// A window's surface in a test: frames drawn into it, one after the other.
struct Window {
    device: wgpu::Device,
    queue: wgpu::Queue,
    texture: wgpu::Texture,
    frames: u32,
}

impl Window {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Window {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("window"),
            size: wgpu::Extent3d {
                width: W,
                height: H,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        Window {
            device: device.clone(),
            queue: queue.clone(),
            texture,
            frames: 0,
        }
    }

    /// A frame as a window draws it: the sheet's pixels are asked for, then the frame is
    /// recorded and given to the GPU. How long that held the caller, in milliseconds.
    fn frame(&mut self, r: &mut WorldRenderer, map: &MapFrame) -> f64 {
        let clock = Instant::now();
        if let Some(image) = &map.sheet.image {
            let _ = image.layout(&mut |path| r.image_size(path));
        }
        r.set_map(Some(map.clone()));
        let view = self.texture.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        r.draw(
            &camera(),
            f64::from(self.frames) / 60.0,
            &view,
            &mut encoder,
        )
        .unwrap();
        self.queue.submit([encoder.finish()]);
        self.frames += 1;
        clock.elapsed().as_secs_f64() * 1000.0
    }

    fn pixels(&self) -> Vec<u8> {
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: u64::from(W * H * 4),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(W * 4),
                    rows_per_image: None,
                },
            },
            self.texture.size(),
        );
        self.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| ());
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        buffer.slice(..).get_mapped_range().unwrap().to_vec()
    }
}

/// Frames of `map` until its sheet is all on the GPU: `bytes` were uploaded.
fn until_uploaded(window: &mut Window, r: &mut WorldRenderer, map: &MapFrame, bytes: u64) {
    let clock = Instant::now();
    while r.map_counts().sheet_bytes < bytes {
        window.frame(r, map);
        assert!(clock.elapsed().as_secs() < 300, "{:?}", r.map_counts());
    }
}

/// The bytes of a square image and its mips down to one pixel.
fn with_mips(side: u32) -> u64 {
    std::iter::successors(Some(u64::from(side)), |s| (*s > 1).then_some(s / 2))
        .map(|s| s * s * 4)
        .sum()
}

fn save(name: &str, rgba: &[u8]) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("render-map-open-{name}.png"));
    std::fs::write(path, encode_png(rgba, W, H).unwrap()).unwrap();
}

fn different(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len());
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .filter(|(a, b)| a != b)
        .count()
}

/// FNV-1a of a picture's bytes, to compare pictures of two builds of the engine.
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[test]
fn sixty_still_frames_build_their_quads_once() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut r = renderer(&device, &queue, 512);
    let mut window = Window::new(&device, &queue);
    let mut map = MapFrame::new(sheet(512, town(512.0, 12)));
    map.view = MapView::at([256.0, 256.0], 2.0);
    window.frame(&mut r, &map);
    until_uploaded(&mut window, &mut r, &map, with_mips(512));
    window.frame(&mut r, &map);
    let before = r.map_counts();
    assert!(before.quads_built > 0 && before.quads_drawn > 0);
    for _ in 0..60 {
        window.frame(&mut r, &map);
    }
    let after = r.map_counts();
    println!("sixty still frames: {before:?} to {after:?}");
    assert_eq!(after.quads_built, before.quads_built);
    assert_eq!(after.quads_drawn, before.quads_drawn);
    // The cursor alone moves: its cross is built, and nothing of the sheet.
    map.cursor_px = Some([100.0, 80.0]);
    window.frame(&mut r, &map);
    let cursor = r.map_counts().quads_built - after.quads_built;
    assert!((4..=32).contains(&cursor), "{cursor} quads for a cursor");
    // Panned at the same zoom: the features that came into view are built, no other again.
    map.cursor_px = None;
    map.view = MapView::at([266.0, 256.0], 2.0);
    window.frame(&mut r, &map);
    let panned = r.map_counts().quads_built - after.quads_built - cursor;
    assert!(
        panned * 5 < after.quads_drawn,
        "{panned} quads built for a pan of {} drawn",
        after.quads_drawn
    );
}

#[test]
fn features_outside_the_picture_are_not_in_the_frame() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut r = renderer(&device, &queue, 1024);
    let mut window = Window::new(&device, &queue);
    // The town lies in the sheet's north-west corner, the view in the south-east one.
    let view = MapView::at([900.0, 900.0], 4.0);
    let mut town = MapFrame::new(sheet(1024, town(400.0, 14)));
    town.view = view;
    let mut bare = MapFrame::new(sheet(1024, Vec::new()));
    bare.view = view;
    let mut drawn = |map: &MapFrame, r: &mut WorldRenderer| {
        window.frame(r, map);
        until_uploaded(&mut window, r, map, with_mips(1024));
        window.frame(r, map);
        r.map_counts().quads_drawn
    };
    let (with, without) = (drawn(&town, &mut r), drawn(&bare, &mut r));
    println!("nothing in view: {with} quads, without features {without}");
    assert_eq!(with, without);
    // They are there when the view is.
    town.view = MapView::at([200.0, 200.0], 4.0);
    assert!(drawn(&town, &mut r) > without + 50);
}

#[test]
fn a_sheet_is_uploaded_in_portions_while_the_map_is_drawn() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    const SIDE: u32 = 2048;
    let mut r = renderer(&device, &queue, SIDE);
    let mut window = Window::new(&device, &queue);
    let mut map = MapFrame::new(sheet(SIDE, town(800.0, 10)));
    map.view = MapView::at([400.0, 300.0], 1.0);
    let whole = with_mips(SIDE);
    let (mut most, mut before, mut frames) = (0, 0, 0);
    let mut first = Vec::new();
    let clock = Instant::now();
    while before < whole {
        window.frame(&mut r, &map);
        if frames == 0 {
            first = window.pixels();
        }
        let now = r.map_counts().sheet_bytes;
        most = most.max(now - before);
        before = now;
        frames += 1;
        assert!(clock.elapsed().as_secs() < 300, "{:?}", r.map_counts());
    }
    println!("{whole} bytes of a sheet in {frames} frames, the largest upload {most}");
    save("first-frame", &first);
    window.frame(&mut r, &map);
    let there = window.pixels();
    save("sheet-there", &there);
    assert!(most <= MAX_FRAME_BYTES, "{most} bytes in one frame");
    // The first frame has the map without its sheet: the paper's colour, and the features.
    let paper = [220u8, 214, 200];
    let ink = |px: &[u8]| {
        px.as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p.iter().zip(paper).all(|(a, b)| a.abs_diff(b) <= 1))
            .count()
    };
    assert!(ink(&first) > 10_000, "{} pixels of paper", ink(&first));
    assert!(ink(&there) < 100, "{} pixels of paper", ink(&there));
    assert_eq!(r.map_problem(), None);
    // And what a window ends with is what a picture, which waits for the sheet, shows.
    let mut other = renderer(&device, &queue, SIDE);
    other.set_map(Some(map.clone()));
    let picture = still(&mut other);
    assert_eq!(picture.problems, Vec::<String>::new());
    assert_eq!(different(&there, &picture.rgba), 0);
}

#[test]
fn a_map_panned_to_a_place_is_the_map_opened_there() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let sheet = sheet(1024, town(1024.0, 20));
    let mut moved = renderer(&device, &queue, 1024);
    for (zoom, name) in [(0.0, "whole"), (0.7, "far"), (2.0, "near"), (6.5, "close")] {
        for (at, place) in [([300.0, 280.0], "west"), ([733.25, 611.5], "east")] {
            let mut map = MapFrame::new(sheet.clone());
            map.view = MapView::at(at, zoom);
            moved.set_map(Some(map.clone()));
            let panned = still(&mut moved);
            let mut fresh = renderer(&device, &queue, 1024);
            fresh.set_map(Some(map));
            let opened = still(&mut fresh);
            assert_eq!(panned.problems, Vec::<String>::new());
            println!("picture {name} {place}: {:016x}", hash(&opened.rgba));
            save(&format!("{name}-{place}"), &opened.rgba);
            assert_eq!(
                different(&panned.rgba, &opened.rgba),
                0,
                "{name} {place}: the panned map is another picture"
            );
        }
    }
}

#[test]
fn a_broken_or_missing_sheet_gives_the_error_it_gave() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let why = "The sheet `city` is not drawn: image (`maps/city.png`) could not be read; \
               provide a PNG or JPEG of at most 8192 pixels per side.";
    let mut r = renderer(&device, &queue, 0);
    let mut window = Window::new(&device, &queue);
    let map = MapFrame::new(sheet(512, town(512.0, 4)));
    window.frame(&mut r, &map);
    assert_eq!(r.map_problem(), Some(why), "missing");
    let good = raster(512);
    // Not an image, and one whose header is right and whose pixels end half way.
    for broken in [b"not a png".to_vec(), good[..good.len() / 2].to_vec()] {
        r.provide_asset(SHEET, broken);
        let clock = Instant::now();
        while r.map_problem().is_none() || clock.elapsed().as_millis() < 50 {
            window.frame(&mut r, &map);
            assert!(
                clock.elapsed().as_secs() < 60,
                "a broken sheet told nothing"
            );
        }
        assert_eq!(r.map_problem(), Some(why));
        assert_eq!(r.image_size(SHEET), None);
        let _ = still(&mut r);
        assert_eq!(r.map_problem(), Some(why), "in a picture");
    }
    // Handed over after all: the sheet is drawn, and nothing is left of the problem.
    r.provide_asset(SHEET, good);
    let _ = still(&mut r);
    assert_eq!(r.map_problem(), None);
}

/// A measurement, not a gate: how long a frame holds the window when a sheet of 8192 x 8192
/// pixels opens, and what 3700 features cost every frame, in view and out of it.
///
/// `cargo test --release -p gamecraft-render --test map_open -- --ignored --nocapture`
#[test]
#[ignore = "a measurement; run it in release on a quiet machine"]
fn bench_a_large_sheet_and_many_features() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut window = Window::new(&device, &queue);
    for (side, name) in [(8192, "8192 x 8192"), (4600, "4600 x 4600")] {
        let mut r = renderer(&device, &queue, side);
        // Frames without a map first: pipelines, the empty scene.
        let mut none = MapFrame::new(sheet(512, Vec::new()));
        none.view = MapView::WHOLE;
        let mut map = MapFrame::new(sheet(side, Vec::new()));
        map.view = MapView::WHOLE;
        let mut warm = renderer(&device, &queue, 64);
        for _ in 0..5 {
            window.frame(&mut warm, &none);
        }
        r.set_map(None);
        let clock = Instant::now();
        let (mut times, mut there_ms) = (Vec::new(), 0.0);
        while r.map_counts().sheet_bytes < with_mips(side) || times.len() < 30 {
            times.push(window.frame(&mut r, &map));
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("the GPU answers");
            if there_ms == 0.0 && r.map_counts().sheet_bytes >= with_mips(side) {
                there_ms = clock.elapsed().as_secs_f64() * 1000.0;
            }
        }
        let longest = times.iter().copied().fold(0.0, f64::max);
        println!(
            "BENCH open {name}: longest frame {longest:.1} ms, first {:.1} ms, {} frames, \
             there after {there_ms:.0} ms",
            times[0],
            times.len()
        );
    }
    let side = 4096;
    let mut r = renderer(&device, &queue, side);
    let mut features = town(1500.0, 55);
    features.truncate(3697);
    let map = MapFrame::new(sheet(side, features));
    for (view, name) in [
        (MapView::WHOLE, "all in view"),
        (MapView::at([700.0, 700.0], 3.0), "some in view"),
        (MapView::at([3500.0, 3500.0], 3.0), "none in view"),
    ] {
        let mut map = map.clone();
        map.view = view;
        window.frame(&mut r, &map);
        until_uploaded(&mut window, &mut r, &map, with_mips(side));
        let mut frames: Vec<(f64, f64)> = (0..120)
            .map(|_| {
                let whole = window.frame(&mut r, &map);
                let encode = r.last_timings().encode_ms;
                device
                    .poll(wgpu::PollType::wait_indefinitely())
                    .expect("the GPU answers");
                (whole, encode)
            })
            .collect();
        frames.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (whole, encode) = frames[frames.len() / 2];
        println!(
            "BENCH still, {name}: median frame {whole:.2} ms, of which encode {encode:.2} ms, \
             {:?}",
            r.map_counts()
        );
    }
}
