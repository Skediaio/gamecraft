//! Vector map stills and screen-space measurements at both ends of the zoom range.

#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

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
    let mut renderer = WorldRenderer::new(device, queue);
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
        // A sample well inside the polyline. Count the core and its strongest coverage,
        // excluding the antialias fringe and the neutral map paper.
        let line_width = (112..132)
            .filter(|&y| {
                let [r, g, b, _] = pixel(&picture, 140, y);
                r > 165 && g < 95 && b < 95
            })
            .count();
        // Full-step black-to-white contrast would be 255 codes. Allow for the underlying
        // paper, but require an edge steep enough to distinguish a hard bitmap step from blur.
        let gradient = ((label_x - 4)..(label_x + 4))
            .map(|x| pixel(&picture, x, 120)[1].abs_diff(pixel(&picture, x + 1, 120)[1]))
            .max()
            .unwrap();
        println!("{name}: line core {line_width} px, maximum glyph gradient {gradient}");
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
            (1..=2).contains(&line_width),
            "{name}: line width {line_width}"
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
