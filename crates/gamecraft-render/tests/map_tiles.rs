//! Pixel equivalence across both seams of a 2-by-2 mosaic.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use gamecraft_render::{
    Camera, MapFrame, MapView, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu,
};
use gamecraft_world::World;
use serde_json::json;
use std::sync::Arc;

const WIDTH: u32 = 96;
const HEIGHT: u32 = 72;
const SEAM_X: u32 = 52;
const SEAM_Y: u32 = 40;

fn png(left: u32, top: u32, width: u32, height: u32) -> Vec<u8> {
    let pixels: Vec<_> = (top..top + height)
        .flat_map(|y| {
            (left..left + width).flat_map(move |x| [100 + x as u8, 120 + y as u8, 91, 255])
        })
        .collect();
    encode_png(&pixels, width, height).unwrap()
}

fn frame(image: serde_json::Value, zoom: f64) -> MapFrame {
    let sheet = serde_json::from_value(json!({
        "name": "sheet",
        "image": image,
        "world_to_image": {
            "a": [0, 0], "a_px": [0, 0], "b": [96, 0], "b_px": [96, 0]
        },
        "grid": {"origin_m": [0, 0], "square_m": 19, "figures": 6}
    }))
    .unwrap();
    let mut frame = MapFrame::new(Arc::new(sheet));
    frame.view = MapView {
        centre_m: [50.0, 38.0],
        zoom,
    };
    frame.ruler_m = Some([[32.0, 28.0], [64.0, 47.0]]);
    frame
}

fn picture(renderer: &mut WorldRenderer, frame: MapFrame) -> Picture {
    renderer.set_map(Some(frame));
    let picture = renderer
        .render(&PictureRequest {
            width: WIDTH,
            height: HEIGHT,
            camera: Camera {
                position: [0.0, 1.0, 0.0],
                target: [0.0, 1.0, -1.0],
                fov_y_deg: 70.0,
            },
            time_s: 0.0,
            exposure: None,
            shadow_filter: None,
        })
        .unwrap();
    assert_eq!(renderer.map_problem(), None);
    picture
}

fn renderer() -> Option<WorldRenderer> {
    let (device, queue) = match headless_gpu() {
        Ok(gpu) => gpu,
        Err(error) if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() != Ok("1") => {
            println!("skipping GPU test: {error}");
            return None;
        }
        Err(error) => panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {error}"),
    };
    let mut renderer = WorldRenderer::new_for_stills(device, queue);
    let _ = renderer.sync(&World::new("sheet", 1), None);
    Some(renderer)
}

#[test]
fn mosaic_matches_the_same_pixels_in_one_texture() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    renderer.provide_asset("whole.png", png(0, 0, WIDTH, HEIGHT));
    renderer.provide_asset("a.png", png(0, 0, SEAM_X, SEAM_Y));
    renderer.provide_asset("b.png", png(SEAM_X, 0, WIDTH - SEAM_X, SEAM_Y));
    renderer.provide_asset("c.png", png(0, SEAM_Y, SEAM_X, HEIGHT - SEAM_Y));
    renderer.provide_asset(
        "d.png",
        png(SEAM_X, SEAM_Y, WIDTH - SEAM_X, HEIGHT - SEAM_Y),
    );

    for (zoom, tolerance) in [(0.0, 2), (1.0, 0), (2.5, 2)] {
        let single = picture(&mut renderer, frame(json!("whole.png"), zoom));
        let tiled = picture(
            &mut renderer,
            frame(
                json!({
                    "tiles": [["a.png", "b.png"], ["c.png", "d.png"]],
                    "tile_px": [SEAM_X, SEAM_Y]
                }),
                zoom,
            ),
        );
        assert_eq!(tiled.rgba.len(), (WIDTH * HEIGHT * 4) as usize);
        // All pixels are checked, including the seam crossing, grid and ruler.
        // Clamped linear filtering at the tile edge can differ by one source shade.
        let max_delta = single
            .rgba
            .iter()
            .zip(&tiled.rgba)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        println!(
            "{zoom}x zoom: compared {} pixels, max channel delta {max_delta}",
            WIDTH * HEIGHT
        );
        assert!(
            max_delta <= tolerance,
            "{zoom}x zoom: channel delta {max_delta} > {tolerance}"
        );

        for (kind, image) in [("single", single), ("tiled", tiled)] {
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join(format!("render-map-tiles-{kind}-{zoom}.png"));
            std::fs::write(path, encode_png(&image.rgba, WIDTH, HEIGHT).unwrap()).unwrap();
        }
    }
}

fn checker(width: u32, height: u32) -> Vec<u8> {
    let pixels: Vec<_> = (0..height)
        .flat_map(|y| {
            (0..width).flat_map(move |x| {
                let v = if (x + y) % 2 == 0 { 0 } else { 255 };
                [v, v, v, 255]
            })
        })
        .collect();
    encode_png(&pixels, width, height).unwrap()
}

fn checker_frame(image: serde_json::Value) -> MapFrame {
    let sheet = serde_json::from_value(json!({
        "name": "checker",
        "image": image,
        "world_to_image": {
            "a": [0, 0], "a_px": [0, 0], "b": [576, 0], "b_px": [576, 0]
        },
        "grid": {"origin_m": [-200, -200], "square_m": 2000, "figures": 6}
    }))
    .unwrap();
    MapFrame::new(Arc::new(sheet))
}

#[test]
fn checkerboard_at_fit_is_flat_mid_gray_including_tile_seams() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    renderer.provide_asset("whole.png", checker(576, 432));
    renderer.provide_asset("a.png", checker(320, 256));
    renderer.provide_asset("b.png", checker(256, 256));
    renderer.provide_asset("c.png", checker(320, 176));
    renderer.provide_asset("d.png", checker(256, 176));

    let single = picture(&mut renderer, checker_frame(json!("whole.png")));
    let tiled = picture(
        &mut renderer,
        checker_frame(json!({
            "tiles": [["a.png", "b.png"], ["c.png", "d.png"]],
            "tile_px": [320, 256]
        })),
    );
    for (name, image) in [("single", single), ("tiled", tiled)] {
        let interior: Vec<_> = (5..HEIGHT - 5)
            .flat_map(|y| (5..WIDTH - 5).map(move |x| (y * WIDTH + x) as usize * 4))
            .map(|index| f64::from(image.rgba[index]))
            .collect();
        let count = interior.len() as f64;
        let mean = interior.iter().sum::<f64>() / count;
        let variance = interior
            .iter()
            .map(|value| (value - mean) * (value - mean))
            .sum::<f64>()
            / count;
        let max_delta = interior
            .iter()
            .map(|value| (value - 188.0).abs())
            .fold(0.0, f64::max);
        println!(
            "{name} at fit: mean {mean:.3}, variance {variance:.3}, max deviation {max_delta}"
        );
        // An equal black/white average in linear light encodes to sRGB 188.
        // Check the whole interior pixel by pixel as well as overall variance to catch thin seams.
        assert!((mean - 188.0).abs() <= 1.0);
        assert!(variance <= 1.0);
        assert!(max_delta <= 1.0);
    }
}
