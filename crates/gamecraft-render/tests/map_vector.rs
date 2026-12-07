//! Vector map stills and screen-space measurements at both ends of the zoom range.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use gamecraft_math::{Portable, deg_to_rad};
use gamecraft_project::MapSheet;
use gamecraft_render::{
    Camera, MapFrame, MapView, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu,
    max_zoom,
};
use serde_json::json;
use std::sync::Arc;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;
const FONT: &str = "ui/glyph.png";

#[test]
fn vector_line_width_and_glyph_edges_survive_zoom() {
    let (device, queue) = match headless_gpu() {
        Ok(gpu) => gpu,
        Err(error) => {
            assert_ne!(
                std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref(),
                Ok("1"),
                "No GPU: {error}"
            );
            eprintln!("Skipping GPU test: {error}");
            return;
        }
    };
    let mut renderer = WorldRenderer::new_for_stills(device, queue);
    // A hard-edged letter with a transparent cell border.
    let mut glyph = Vec::new();
    for y in 0..8 {
        for x in 0..8 {
            let ink = (1..7).contains(&y) && (x == 1 || x == 6 || y == 1 || y == 4);
            glyph.extend(if ink { [255; 4] } else { [0; 4] });
        }
    }
    renderer.provide_asset(FONT, encode_png(&glyph, 8, 8).unwrap());
    let data = json!({
        "name": "vector",
        "grid": {"origin_m": [-310, 230], "square_m": 160, "figures": 6},
        "font": {"image": FONT, "chars": "A", "height": 0.032},
        "body": [[-224, -170], [224, 170]],
        "max_zoom_px_per_m": 8,
        "vector": {
            "extent_m": [[-320, -240], [320, 240]],
            "features": [
                {"kind": "area", "outer": [[-190, -125], [-60, -125], [-60, -20], [-170, -10]],
                    "holes": [[[-150, -80], [-95, -80], [-95, -47], [-150, -47]]],
                    "fill": [0.11, 0.32, 0.26, 1], "outline": {"color": [0.22, 0.45, 0.37, 1], "width_px": 1}},
                {"kind": "line", "points": [[-250, 0.75], [0, 0.75]], "width_px": 1, "color": [1, 0, 0, 1]},
                {"kind": "line", "points": [[25, 115], [25, 39], [125, -55], [245, -55]], "dash_m": 12,
                    "width_m": 2, "color": [0.62, 0.52, 0.26, 1]},
                {"kind": "label", "at": [8, 0], "text": "A", "size_px": 8, "color": [0, 0, 0, 1]}
            ]
        }
    });
    let sheet: MapSheet = serde_json::from_value(data.clone()).unwrap();
    let zoom_cap = max_zoom(&sheet);
    let mut frame = MapFrame::new(Arc::new(sheet));
    let request = PictureRequest {
        width: WIDTH,
        height: HEIGHT,
        camera: Camera {
            position: [0.0, 2.0, 0.0],
            target: [0.0, 2.0, -1.0],
            fov_y_deg: 70.0,
        },
        time_s: 0.0,
        exposure: None,
        shadow_filter: None,
    };
    for (name, view, label_x) in [
        ("fit", MapView::WHOLE, 164),
        ("max", MapView::at([0.0; 2], zoom_cap), 224),
    ] {
        frame.view = view;
        renderer.set_map(Some(frame.clone()));
        let picture = renderer.render(&request).unwrap();
        assert!(picture.problems.is_empty(), "{:?}", picture.problems);
        // A sample well inside the polyline: the ink it holds, the share of each pixel's way
        // from the paper to the pure red, summed over the rows (a line of one pixel holds one
        // pixel of ink wherever it falls between two rows).
        let paper_g = linear(pixel(&picture, 140, 150)[1]);
        let line_width: f64 = (112..132)
            .map(|y| 1.0 - linear(pixel(&picture, 140, y)[1]) / paper_g)
            .sum();
        // Full-step black-to-white contrast would be 255 codes. Allow for the underlying
        // paper, but require an edge steep enough to distinguish a hard bitmap step from blur.
        let gradient = ((label_x - 4)..(label_x + 4))
            .map(|x| pixel(&picture, x, 120)[1].abs_diff(pixel(&picture, x + 1, 120)[1]))
            .max()
            .unwrap();
        println!("{name}: line ink {line_width:.2} px, maximum glyph gradient {gradient}");
        save(&picture, name);
        if view.whole() {
            let mut unbounded = data.clone();
            unbounded.as_object_mut().unwrap().remove("body");
            renderer.set_map(Some(MapFrame::new(Arc::new(
                serde_json::from_value(unbounded).unwrap(),
            ))));
            let full = renderer.render(&request).unwrap();
            // The grid at x=88 crosses both samples without the body. The upper sample
            // is in the margin, the lower one is inside the frame.
            let outside = pixel(&picture, 88, 20)[1].abs_diff(pixel(&full, 88, 20)[1]);
            let inside = pixel(&picture, 88, 62)[1].abs_diff(pixel(&full, 88, 62)[1]);
            println!("grid clipping: margin delta {outside}, body delta {inside}");
            assert!(outside > 5, "grid remained in the margin");
            assert!(inside <= 1, "grid changed inside the body");
        }
        assert!(
            (0.8..=1.25).contains(&line_width),
            "{name}: the one-pixel line holds {line_width:.2} px of ink"
        );
        assert!(gradient > 150, "{name}: glyph gradient {gradient}");
    }

    // The limit is specific to point sprites, including assets that are valid sprite files.
    // Two instances share the rejection and an out-of-view image is never requested.
    const BIG: &str = "ui/oversized.png";
    renderer.provide_asset(BIG, encode_png(&vec![255; 513 * 4], 513, 1).unwrap());
    let mut invalid = data;
    invalid["vector"]["features"] = json!([
        {"kind":"point", "at":[0,0], "image":BIG, "size_px":12},
        {"kind":"point", "at":[1,1], "image":BIG, "size_px":12},
        {"kind":"point", "at":[200,100], "image":"ui/offscreen.png", "size_px":12}
    ]);
    let mut frame = MapFrame::new(Arc::new(serde_json::from_value(invalid).unwrap()));
    frame.view = MapView::at([0.0; 2], zoom_cap);
    renderer.set_map(Some(frame));
    let refused = renderer.render(&request).unwrap();
    let [problem] = refused.problems.as_slice() else {
        panic!("Expected one rejected symbol: {:?}", refused.problems);
    };
    assert!(problem.contains("vector.features[0].image"), "{problem}");
    assert!(
        problem.contains("512") && problem.contains(BIG),
        "{problem}"
    );
}

fn pixel(picture: &Picture, x: u32, y: u32) -> [u8; 4] {
    let start = ((y * picture.width + x) * 4) as usize;
    picture.rgba[start..start + 4].try_into().unwrap()
}

fn save(picture: &Picture, zoom: &str) {
    let out = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out"),
        std::path::PathBuf::from,
    );
    std::fs::create_dir_all(&out).unwrap();
    let path = out.join(format!("render-map-vector-{zoom}.png"));
    std::fs::write(
        &path,
        encode_png(&picture.rgba, picture.width, picture.height).unwrap(),
    )
    .unwrap();
    println!("wrote {}", path.display());
}

// ---- a pack's sheet with its buildings and a label, sharp at every zoom -----------------------------

/// The sheet is a pack's paper map at half a pixel a metre (4 000 m in 2 000 px, as a sheet cut
/// for the engine is), 1280 x 720 pictures.
const ZOOM_W: u32 = 1280;
const ZOOM_H: u32 = 720;
/// Where the building's left wall is put on every picture: a pixel's centre and a quarter, so
/// that no edge of the stroke falls on a pixel's centre or a pixel's edge.
const WALL_X: f64 = 400.25;
const LABEL_TEXT: &str = "BRIDGE";
/// The label's capitals in the font's cells: seven rows at three times (21 px asked for).
const GLYPH_ROWS: u32 = 21;
/// A capital shorter than this is not read at a glance.
const LEGIBLE_CAPS_PX: u32 = 12;

/// The sheet's raster: paper, and the first building baked in as the raster draws it (one
/// block of whole texels, each two metres).
fn paper_png() -> Vec<u8> {
    let side = 2000u32;
    let paper = [236u8, 229, 212, 255];
    let block = [84u8, 72, 60, 255];
    let mut px = Vec::with_capacity((side * side * 4) as usize);
    for v in 0..side {
        for u in 0..side {
            let baked = (1011..1015).contains(&u) && (986..989).contains(&v);
            px.extend(if baked { block } else { paper });
        }
    }
    encode_png(&px, side, side).unwrap()
}

/// The label's font: six capitals of 5 x 7 in cells of 5 x 8, white on transparent.
fn label_font_png() -> Vec<u8> {
    const GLYPHS: [[&str; 7]; 6] = [
        [
            "####.", "#...#", "#...#", "####.", "#...#", "#...#", "####.",
        ],
        [
            "####.", "#...#", "#...#", "####.", "#.#..", "#..#.", "#...#",
        ],
        [
            "#####", "..#..", "..#..", "..#..", "..#..", "..#..", "#####",
        ],
        [
            "####.", "#...#", "#...#", "#...#", "#...#", "#...#", "####.",
        ],
        [
            ".####", "#....", "#....", "#.###", "#...#", "#...#", ".####",
        ],
        [
            "#####", "#....", "#....", "####.", "#....", "#....", "#####",
        ],
    ];
    let (w, h) = (30u32, 8u32);
    let mut px = vec![0u8; (w * h * 4) as usize];
    for (g, rows) in GLYPHS.iter().enumerate() {
        for (y, row) in rows.iter().enumerate() {
            for (x, c) in row.bytes().enumerate() {
                if c == b'#' {
                    let at = ((y as u32 * w + g as u32 * 5 + x as u32) * 4) as usize;
                    px[at..at + 4].copy_from_slice(&[255; 4]);
                }
            }
        }
    }
    encode_png(&px, w, h).unwrap()
}

/// The sheet: the raster under a vector layer of two buildings (one turned), a road with a
/// bend, a dashed contour and a label; without the layer, the raster alone (the building baked
/// in). The grid is a kilometre wide, clear of everything measured.
fn zoom_sheet(vector: bool) -> serde_json::Value {
    let mut sheet = json!({
        "name": "city",
        "image": "maps/city.png",
        "world_to_image": {"a": [0, 0], "a_px": [1000, 1000], "b": [1000, 0], "b_px": [1500, 1000]},
        "grid": {"origin_m": [-500, -500], "square_m": 1000, "figures": 4},
        "font": {"image": "ui/label.png", "chars": LABEL_TEXT},
        "max_zoom_px_per_m": 8
    });
    if vector {
        let mut features = Vec::new();
        // Rows of houses round the one that is measured (the first of the first row).
        let rows: [[(f64, f64); 5]; 4] = [
            [
                (4.0, 14.0),
                (20.0, 32.0),
                (38.0, 48.0),
                (54.0, 66.0),
                (72.0, 80.0),
            ],
            [
                (4.0, 16.0),
                (22.0, 30.0),
                (38.0, 48.0),
                (56.0, 68.0),
                (0.0, 0.0),
            ],
            [
                (2.0, 12.0),
                (18.0, 28.0),
                (36.0, 48.0),
                (56.0, 66.0),
                (0.0, 0.0),
            ],
            [
                (0.0, 12.0),
                (18.0, 30.0),
                (40.0, 52.0),
                (60.0, 70.0),
                (0.0, 0.0),
            ],
        ];
        let depths = [(-30.0, -21.0), (-16.0, -8.0), (-2.0, 7.0), (70.0, 78.0)];
        for (row, (z0, z1)) in rows.iter().zip(depths) {
            for &(x0, x1) in row {
                if x1 > x0 {
                    features.push(house(x0, x1, z0, z1));
                }
            }
        }
        // A house turned a third of a right angle, at the east end of the second row.
        features.push(json!({
            "kind": "area", "outer": rotated([78.0, -12.0], 7.0, 4.5, 30.0),
            "fill": [0.78, 0.66, 0.5, 1],
            "outline": {"color": [0.1, 0.07, 0.05, 1], "width_px": 1}
        }));
        features.push(json!({
            "kind": "line", "points": [[-200, -75], [-84, -75], [-44, -40], [-44, 90], [-44, 200]],
            "width_m": 6, "caps": "round", "color": [0.72, 0.66, 0.56, 1]
        }));
        features.push(json!({
            "kind": "line", "points": [[-200, 56], [30, 56], [80, 20], [200, -10]],
            "width_m": 6, "caps": "round", "color": [0.72, 0.66, 0.56, 1]
        }));
        for z in [-60.0, 100.0] {
            features.push(json!({
                "kind": "line", "points": [[-200, z], [200, z]], "width_px": 1,
                "dash_m": 10, "color": [0.55, 0.45, 0.3, 1]
            }));
        }
        features.push(json!({
            "kind": "label", "at": [50, 30], "text": LABEL_TEXT, "size_px": 21,
            "color": [0.12, 0.09, 0.07, 1]
        }));
        sheet["vector"] = json!({"extent_m": [[-2000, -2000], [2000, 2000]], "features": features});
    }
    sheet
}

/// A house from `x0` to `x1` and `z0` to `z1` metres: a fill and a one-pixel outline.
fn house(x0: f64, x1: f64, z0: f64, z1: f64) -> serde_json::Value {
    json!({
        "kind": "area", "outer": [[x0, z0], [x1, z0], [x1, z1], [x0, z1]],
        "fill": [0.8, 0.72, 0.58, 1],
        "outline": {"color": [0.1, 0.07, 0.05, 1], "width_px": 1}
    })
}

/// A rectangle of half `hx` by `hz` metres about `centre`, turned by `deg` (clockwise seen
/// from above, as a rotation about Y turns it), as a closed ring.
fn rotated(centre: [f64; 2], hx: f64, hz: f64, deg: f64) -> Vec<[f64; 2]> {
    let (sin, cos) = gamecraft_math::Portable::psin_cos(deg_to_rad(deg));
    [[-hx, -hz], [hx, -hz], [hx, hz], [-hx, hz]]
        .into_iter()
        .map(|[x, z]| {
            // About Y: x' = x cos + z sin, z' = -x sin + z cos.
            [centre[0] + x * cos + z * sin, centre[1] - x * sin + z * cos]
        })
        .collect()
}

/// The view that puts the building's left wall at `WALL_X` on the scanline, at `zoom`.
fn wall_view(zoom: f64) -> MapView {
    MapView::at([20.0 + 479.5 / zoom, 14.5], zoom)
}

/// The scanline the wall is measured on.
fn scanline(zoom: f64) -> u32 {
    (360.0 - 20.0 * zoom) as u32
}

fn linear(byte: u8) -> f64 {
    let c = f64::from(byte) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).ppowf(2.4)
    }
}

/// A pixel as linear light.
fn light(picture: &Picture, x: u32, y: u32) -> [f64; 3] {
    let [r, g, b, _] = pixel(picture, x, y);
    [linear(r), linear(g), linear(b)]
}

/// How far `p` is from `from` toward `to`, per channel's share of the way, 0 to 1.
fn coverage(p: [f64; 3], from: [f64; 3], to: [f64; 3]) -> f64 {
    let distance = |a: [f64; 3], b: [f64; 3]| {
        (a[0] - b[0]).ppowi(2) + ((a[1] - b[1]).ppowi(2) + (a[2] - b[2]).ppowi(2))
    };
    (distance(from, p) / distance(from, to).max(1e-9))
        .sqrt()
        .clamp(0.0, 1.0)
}

/// The edge of the wall on the scanline: for the pixel before, the pixel of the wall and the
/// one after, how much ink each holds (its share of the way from its side's colour, the paper
/// before the wall or the fill after it, to the ink), in linear light. Returns the ink per
/// pixel.
fn wall_ink(picture: &Picture, zoom: f64, ink_x: u32, ink_y: u32) -> Vec<f64> {
    let y = scanline(zoom);
    let paper = light(picture, (WALL_X as u32) - 2, y);
    let fill = light(picture, (WALL_X as u32) + 2, y);
    let ink = light(picture, ink_x, ink_y);
    (WALL_X as u32 - 1..WALL_X as u32 + 2)
        .map(|x| {
            let side = if (f64::from(x) + 0.5) < WALL_X {
                paper
            } else {
                fill
            };
            coverage(light(picture, x, y), side, ink)
        })
        .collect()
}

/// The raster's baked block has its left edge one texel (half a metre... two metres) into the
/// building: where it falls on the scanline at `zoom`.
fn block_edge(zoom: f64) -> f64 {
    WALL_X + zoom
}

/// How many pixels the raster's block edge smears over on the scanline: neither paper nor
/// block within ten percent.
fn raster_band(picture: &Picture, zoom: f64) -> usize {
    let y = scanline(zoom);
    let edge = block_edge(zoom) as u32;
    let paper = light(picture, edge - 12, y);
    let block = light(picture, edge + 12, y);
    (edge - 11..edge + 11)
        .filter(|&x| {
            let c = coverage(light(picture, x, y), paper, block);
            (0.1..0.9).contains(&c)
        })
        .count()
}

/// The label's capital height in pixels: the rows with ink in the columns of its first glyph,
/// at the label's place for `zoom`.
fn glyph_height(picture: &Picture, zoom: f64) -> u32 {
    let centre = [400.25 + 15.0 * zoom, 360.0 + 7.75 * zoom];
    let paper = light(picture, centre[0] as u32 - 60, centre[1] as u32);
    let (x0, x1) = ((centre[0] - 44.0) as u32, (centre[0] - 32.0) as u32);
    let (y0, y1) = ((centre[1] - 16.0) as u32, (centre[1] + 16.0) as u32);
    (y0..y1)
        .filter(|&y| {
            (x0..x1).any(|x| {
                let p = light(picture, x, y);
                coverage(p, paper, [0.0; 3]) > 0.25
            })
        })
        .count() as u32
}

#[test]
fn a_buildings_edge_is_one_pixel_wide_at_every_zoom() {
    let (device, queue) = match headless_gpu() {
        Ok(gpu) => gpu,
        Err(error) => {
            assert_ne!(
                std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref(),
                Ok("1"),
                "No GPU: {error}"
            );
            eprintln!("Skipping GPU test: {error}");
            return;
        }
    };
    let mut renderer = WorldRenderer::new_for_stills(device, queue);
    renderer.provide_asset("maps/city.png", paper_png());
    renderer.provide_asset("ui/label.png", label_font_png());
    let request = PictureRequest {
        width: ZOOM_W,
        height: ZOOM_H,
        camera: Camera {
            position: [0.0, 2.0, 0.0],
            target: [0.0, 2.0, -1.0],
            fov_y_deg: 70.0,
        },
        time_s: 0.0,
        exposure: None,
        shadow_filter: None,
    };
    let vector: MapSheet = serde_json::from_value(zoom_sheet(true)).unwrap();
    let raster: MapSheet = serde_json::from_value(zoom_sheet(false)).unwrap();
    let mut heights = Vec::new();
    for zoom in [1.0, 4.0, 8.0, 16.0] {
        let mut frame = MapFrame::new(Arc::new(vector.clone()));
        frame.view = wall_view(zoom);
        renderer.set_map(Some(frame.clone()));
        let picture = renderer.render(&request).unwrap();
        assert!(picture.problems.is_empty(), "{:?}", picture.problems);
        let y = scanline(zoom);
        // The ink is the darkest pixel around the wall.
        let ink_x = (WALL_X as u32 - 1..WALL_X as u32 + 2)
            .min_by(|&a, &b| {
                let lum = |x: u32| light(&picture, x, y).iter().sum::<f64>();
                lum(a).total_cmp(&lum(b))
            })
            .unwrap();
        let ink = wall_ink(&picture, zoom, ink_x, y);
        let band = ink.iter().filter(|&&c| c > 0.1).count();
        let width: f64 = ink.iter().sum();
        let caps = glyph_height(&picture, zoom);
        let road = road_ink(&picture, zoom);
        let quads = gamecraft_render::map::quads(
            &frame,
            [f64::from(ZOOM_W), f64::from(ZOOM_H)],
            &mut |image: &str| {
                Some(if image == "maps/city.png" {
                    (2000, 2000)
                } else {
                    (30, 8)
                })
            },
        )
        .0
        .len();
        println!(
            "vector {zoom}x: wall band {band} px, ink {width:.2} px, road {road:.2} px of {}, capitals {caps} px, {quads} quads",
            3.0 * zoom
        );
        save_as(&picture, &format!("map-vector-{zoom}x"));
        assert!(
            band <= 1,
            "{zoom}x: the building's edge is {band} px wide: {ink:?}"
        );
        assert!(
            width <= 1.1,
            "{zoom}x: the building's edge holds {width:.2} px of ink: {ink:?}"
        );
        // The road of six metres: three pixels at 1x, forty-eight at 16x, to a fifth of a pixel.
        assert!(
            (road - 3.0 * zoom).abs() <= 0.2,
            "{zoom}x: the road is {road:.2} px wide, not {}",
            3.0 * zoom
        );
        assert!(
            caps >= LEGIBLE_CAPS_PX,
            "{zoom}x: the label's capitals are {caps} px"
        );
        heights.push(caps);
    }
    assert!(
        heights.windows(2).all(|h| h[0] == h[1]),
        "the label's size follows the zoom: {heights:?}"
    );
    assert_eq!(heights[0], GLYPH_ROWS, "the label's capitals");
    // The raster alone: the same building baked into the paper, scaled.
    for zoom in [8.0, 16.0] {
        let mut frame = MapFrame::new(Arc::new(raster.clone()));
        frame.view = wall_view(zoom);
        renderer.set_map(Some(frame));
        let picture = renderer.render(&request).unwrap();
        assert!(picture.problems.is_empty(), "{:?}", picture.problems);
        let band = raster_band(&picture, zoom);
        println!("raster {zoom}x: the baked block's edge smears over {band} px");
        save_as(&picture, &format!("map-raster-{zoom}x"));
        assert!(band >= 3, "{zoom}x: the raster's edge is {band} px");
    }
}

/// The east-west road down a column well inside its straight part (world x 5, z 56): the
/// share of each pixel's way from the paper (60 pixels above it) to the road's own colour
/// (the pixel at its middle), summed over the pixels above and below it: the road's width in
/// pixels, wherever its edges fall between pixels.
fn road_ink(picture: &Picture, zoom: f64) -> f64 {
    let column = (WALL_X - 7.5 * zoom) as u32;
    let row = (360.0 + 20.75 * zoom) as u32;
    let reach = (1.5 * zoom + 3.0) as u32;
    let paper = light(picture, column, row - 60);
    let road = light(picture, column, row);
    ((row - reach)..=(row + reach))
        .map(|y| coverage(light(picture, column, y), paper, road))
        .sum()
}

fn save_as(picture: &Picture, name: &str) {
    let out = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out"),
        std::path::PathBuf::from,
    );
    std::fs::create_dir_all(&out).unwrap();
    let path = out.join(format!("{name}.png"));
    std::fs::write(
        &path,
        encode_png(&picture.rgba, picture.width, picture.height).unwrap(),
    )
    .unwrap();
    println!("wrote {}", path.display());
}
